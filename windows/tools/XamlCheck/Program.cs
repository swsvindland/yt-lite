// Checks WinUI XAML against compiled types without the XAML compiler:
// element attributes, property elements, x:Bind paths (and function
// bindings), TwoWay setters, Style setters, template setter targets and
// StaticResource keys. Usage: XamlCheck <assembly dir> <xaml root>
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Xml.Linq;

var dir = args[0];
var root = args[1];
XNamespace X = "http://schemas.microsoft.com/winfx/2006/xaml";
XNamespace P = "http://schemas.microsoft.com/winfx/2006/xaml/presentation";
var runtime = RuntimeEnvironment.GetRuntimeDirectory();
var files = Directory.GetFiles(dir, "*.dll").Concat(Directory.GetFiles(runtime, "*.dll"))
    .GroupBy(System.IO.Path.GetFileName).Select(g => g.First()).ToList();
using var mlc = new MetadataLoadContext(new PathAssemblyResolver(files), "System.Private.CoreLib");
var assemblies = new List<Assembly>();
foreach (var f in Directory.GetFiles(dir, "*.dll"))
{
    try { assemblies.Add(mlc.LoadFromAssemblyPath(f)); } catch (BadImageFormatException) { }
}
var types = new Dictionary<string, Type>();
foreach (var a in assemblies)
{
    Type?[] ts;
    try { ts = a.GetTypes(); } catch (ReflectionTypeLoadException e) { ts = e.Types; }
    foreach (var t in ts) if (t?.FullName is { } n) types.TryAdd(n, t);
}
string[] winuiNamespaces = ["Microsoft.UI.Xaml.Controls", "Microsoft.UI.Xaml", "Microsoft.UI.Xaml.Media", "Microsoft.UI.Xaml.Documents",
    "Microsoft.UI.Xaml.Input", "Microsoft.UI.Xaml.Controls.Primitives", "Microsoft.UI.Xaml.Media.Animation", "Microsoft.UI.Xaml.Shapes", "Microsoft.UI.Xaml.Media.Imaging", "Microsoft.UI.Xaml.Automation", "Windows.UI"];
var problems = new List<string>();
var notes = new List<string>();
var keys = new HashSet<string>();
var xamlFiles = Directory.GetFiles(root, "*.xaml", SearchOption.AllDirectories).Where(f => !f.Contains("/obj/") && !f.Contains("/bin/")).OrderBy(f => f).ToList();
foreach (var f in xamlFiles)
    foreach (var e in XDocument.Load(f).Descendants())
        if (e.Attribute(X + "Key")?.Value is { } k) keys.Add(k);

Type? Resolve(XName name, Dictionary<string, string>? prefixes = null)
{
    var ns = name.NamespaceName;
    if (ns == P.NamespaceName)
    {
        foreach (var n in winuiNamespaces) if (types.TryGetValue($"{n}.{name.LocalName}", out var t)) return t;
        return null;
    }
    if (ns.StartsWith("using:")) return types.GetValueOrDefault($"{ns[6..]}.{name.LocalName}");
    return null;
}

Type? ResolvePrefixed(string prefixed, XElement context)
{
    var parts = prefixed.Split(':');
    var ns = parts.Length == 2 ? context.GetNamespaceOfPrefix(parts[0]) : context.GetDefaultNamespace();
    return ns is null ? null : Resolve(ns + parts[^1]);
}

const BindingFlags Inst = BindingFlags.Public | BindingFlags.Instance | BindingFlags.FlattenHierarchy;
const BindingFlags Stat = BindingFlags.Public | BindingFlags.Static | BindingFlags.FlattenHierarchy;

PropertyInfo? Prop(Type t, string name, BindingFlags flags)
{
    for (var c = t; c is not null; c = c.BaseType)
    {
        var p = c.GetProperties(flags | BindingFlags.DeclaredOnly).FirstOrDefault(p => p.Name == name);
        if (p is not null) return p;
    }
    if (t.IsInterface) foreach (var i in t.GetInterfaces()) if (Prop(i, name, flags) is { } ip) return ip;
    return null;
}

EventInfo? Event(Type t, string name)
{
    for (var c = t; c is not null; c = c.BaseType)
        if (c.GetEvent(name, Inst | BindingFlags.DeclaredOnly) is { } e) return e;
    return null;
}

bool HasAttached(Type owner, string prop) =>
    owner.GetMethods(Stat).Any(m => m.Name == "Get" + prop) || Prop(owner, prop + "Property", Stat) is not null;

// Resolves a property path from `scope`; returns the leaf type (null if broken, with a problem added).
Type? Path(string path, Type scope, XElement el, string where)
{
    path = path.Trim();
    if (path.Length == 0) return scope;
    var call = Regex.Match(path, @"^(?:(?<type>[\w:]+)\.)?(?<method>\w+)\((?<args>.*)\)$");
    if (call.Success)
    {
        var owner = call.Groups["type"].Success ? ResolvePrefixed(call.Groups["type"].Value, el) : scope;
        if (owner is null) { problems.Add($"{where}: function type {call.Groups["type"].Value} not found"); return null; }
        var args = call.Groups["args"].Value.Length == 0 ? [] : call.Groups["args"].Value.Split(',');
        var method = owner.GetMethods(Stat | BindingFlags.Instance).FirstOrDefault(m => m.Name == call.Groups["method"].Value && m.GetParameters().Length == args.Length);
        if (method is null) { problems.Add($"{where}: no method {owner.Name}.{call.Groups["method"].Value}/{args.Length}"); return null; }
        var ps = method.GetParameters();
        for (var i = 0; i < args.Length; i++)
        {
            var a = args[i].Trim();
            if (a.StartsWith('\'') || double.TryParse(a, out _) || a is "x:True" or "x:False" or "x:Null") continue;
            var at = Path(a, scope, el, where);
            if (at is not null && !Assignable(ps[i].ParameterType, at)) problems.Add($"{where}: argument {a} is {at.Name}, {method.Name} takes {ps[i].ParameterType.Name}");
        }
        return method.ReturnType;
    }
    var segments = path.Split('.');
    var current = scope;
    var start = 0;
    // A static path: prefix:Type.Member
    if (segments[0].Contains(':'))
    {
        current = ResolvePrefixed(segments[0], el);
        if (current is null) { problems.Add($"{where}: type {segments[0]} not found"); return null; }
        start = 1;
        var sp = Prop(current, segments[1], Stat);
        if (sp is null) { problems.Add($"{where}: no static {current.Name}.{segments[1]}"); return null; }
        current = sp.PropertyType;
        start = 2;
    }
    for (var i = start; i < segments.Length; i++)
    {
        var s = segments[i];
        var p = Prop(current, s, Inst);
        if (p is not null) { current = p.PropertyType; continue; }
        var field = current.GetField(s, Inst | BindingFlags.NonPublic);
        if (field is not null) { current = field.FieldType; continue; }
        problems.Add($"{where}: {current.Name} has no {s} (path {path})");
        return null;
    }
    return current;
}

bool Assignable(Type target, Type source)
{
    if (target.FullName == "System.Object") return true;
    if (target.IsAssignableFrom(source)) return true;
    var tn = target.FullName; var sn = source.FullName;
    if (tn == sn) return true;
    if (target.IsGenericType && target.GetGenericTypeDefinition().FullName == "System.Nullable`1" && target.GetGenericArguments()[0].FullName == sn) return true;
    if (tn == "Microsoft.UI.Xaml.Visibility" && sn == "System.Boolean") return true;
    if (tn == "System.Double" && sn is "System.Int32" or "System.Single") return true;
    return false;
}

foreach (var file in xamlFiles)
{
    var doc = XDocument.Load(file);
    var name = System.IO.Path.GetRelativePath(root, file);
    var rootEl = doc.Root!;
    var cls = rootEl.Attribute(X + "Class")?.Value;
    var rootType = cls is null ? null : types.GetValueOrDefault(cls);
    if (cls is not null && rootType is null) problems.Add($"{name}: class {cls} not compiled");

    void Walk(XElement el, Type? scope, XElement? template)
    {
        var local = el.Name.LocalName;
        Type? elType;
        if (local.Contains('.'))
        {
            // Property element: Owner.Property
            var parts = local.Split('.');
            var owner = Resolve(el.Name.Namespace + parts[0]);
            if (owner is null) problems.Add($"{name}: unknown type {parts[0]} in <{local}>");
            else if (Prop(owner, parts[1], Inst) is null && !HasAttached(owner, parts[1])) problems.Add($"{name}: {owner.Name} has no property {parts[1]}");
            foreach (var c in el.Elements()) Walk(c, scope, template);
            return;
        }
        elType = Resolve(el.Name);
        if (elType is null)
        {
            if (el.Name.Namespace != X) problems.Add($"{name}: unknown element <{el.Name.LocalName}> ({el.Name.NamespaceName})");
            foreach (var c in el.Elements()) Walk(c, scope, template);
            return;
        }
        var childScope = scope;
        if (local == "DataTemplate" && el.Attribute(X + "DataType")?.Value is { } dt)
        {
            childScope = ResolvePrefixed(dt, el);
            if (childScope is null) problems.Add($"{name}: x:DataType {dt} not found");
        }
        var childTemplate = local == "ControlTemplate" ? el : template;
        foreach (var attr in el.Attributes())
        {
            if (attr.IsNamespaceDeclaration || attr.Name.Namespace != XNamespace.None) continue;
            var an = attr.Name.LocalName;
            var where = $"{name} <{local} {an}>";
            Type? targetType = null;
            if (an.Contains('.'))
            {
                var parts = an.Split('.');
                var owner = Resolve(P + parts[0]);
                if (owner is null || !HasAttached(owner, parts[1])) problems.Add($"{where}: unknown attached property");
            }
            else if (Prop(elType, an, Inst) is { } tp)
            {
                targetType = tp.PropertyType;
            }
            else if (Event(elType, an) is null)
            {
                problems.Add($"{where}: {elType.Name} has no property or event {an}");
                continue;
            }
            var value = attr.Value;
            if (value.StartsWith("{x:Bind"))
            {
                if (scope is null) { problems.Add($"{where}: x:Bind outside a typed scope"); continue; }
                var inner = value[7..^1].Trim();
                var parts = Regex.Split(inner, @",(?![^()]*\))");
                var pathPart = parts[0].Trim();
                var options = parts.Skip(1).Select(p => p.Trim()).ToList();
                if (pathPart.Contains('=') && !pathPart.StartsWith("Path="))
                {
                    options.Insert(0, pathPart);
                    pathPart = "";
                }
                if (pathPart.StartsWith("Path=")) pathPart = pathPart[5..];
                var leaf = Path(pathPart, scope, el, where);
                if (leaf is not null && targetType is not null && !Assignable(targetType, leaf))
                    notes.Add($"{where}: binds {leaf.Name} to {targetType.Name}");
                if (options.Any(o => o.Replace(" ", "") == "Mode=TwoWay"))
                {
                    var segs = pathPart.Split('.');
                    var parent = segs.Length == 1 ? scope : Path(string.Join('.', segs[..^1]), scope, el, where);
                    if (parent is not null && Prop(parent, segs[^1], Inst) is { } leafProp && leafProp.SetMethod is not { IsPublic: true })
                        problems.Add($"{where}: TwoWay to read-only {segs[^1]}");
                }
            }
            else if (Regex.Match(value, @"^\{(StaticResource|ThemeResource) (\w+)\}$") is { Success: true } m)
            {
                if (m.Groups[1].Value == "StaticResource" && !keys.Contains(m.Groups[2].Value))
                    problems.Add($"{where}: no resource {m.Groups[2].Value}");
            }
        }
        // Style setters
        if (local == "Setter")
        {
            var style = el.Ancestors().FirstOrDefault(a => a.Name.LocalName == "Style");
            if (el.Attribute("Property")?.Value is { } prop && style?.Attribute("TargetType")?.Value is { } tt)
            {
                var target = ResolvePrefixed(tt, el);
                if (target is null) problems.Add($"{name}: Style TargetType {tt} not found");
                else if (Prop(target, prop, Inst) is null) problems.Add($"{name}: Setter {prop} isn't a property of {target.Name}");
            }
            if (el.Attribute("Target")?.Value is { } tgt)
            {
                var parts = tgt.Split('.');
                var scopeEl = template ?? el.Document!.Root!;
                var named = scopeEl.Descendants().FirstOrDefault(d => d.Attribute(X + "Name")?.Value == parts[0]);
                var nt = named is null ? null : Resolve(named.Name);
                if (nt is null) problems.Add($"{name}: Setter Target {tgt}: no element {parts[0]}");
                else if (parts[1].StartsWith("(")) { }
                else if (Prop(nt, parts[1], Inst) is null) problems.Add($"{name}: Setter Target {tgt}: {nt.Name} has no {parts[1]}");
            }
        }
        foreach (var c in el.Elements()) Walk(c, childScope, childTemplate);
    }
    Walk(rootEl, rootType, null);
}

foreach (var n in notes.Distinct()) Console.WriteLine($"note  {n}");
foreach (var p in problems.Distinct()) Console.WriteLine($"ERROR {p}");
Console.WriteLine($"{xamlFiles.Count} XAML files, {problems.Distinct().Count()} problems, {notes.Distinct().Count()} notes");
return problems.Count == 0 ? 0 : 1;
