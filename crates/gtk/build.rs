fn main() {
    // Stylesheet and icons, bundled into the binary (needs
    // glib-compile-resources, from the GLib development package).
    glib_build_tools::compile_resources(
        &["data"],
        "data/resources.gresource.xml",
        "yt-lite-gtk.gresource",
    );
}
