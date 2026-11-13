using System.Collections.ObjectModel;
using System.ComponentModel;
using CommunityToolkit.Mvvm.ComponentModel;

namespace YtLite.ViewModels;

/// <summary>One pill in a row of filters ("All", "Unwatched", a topic).</summary>
public sealed partial class Chip(string label, int index) : ObservableObject
{
    public string Label { get; } = label;

    public int Index { get; } = index;

    [ObservableProperty] public partial bool IsSelected { get; set; }
}

/// <summary>A row of chips with exactly one selected (radio buttons in the views).</summary>
public sealed class ChipGroup : ObservableObject
{
    private int _selectedIndex;

    public ChipGroup(IEnumerable<string> labels, int selected = 0)
    {
        Chips = new(labels.Select((label, i) => new Chip(label, i)));
        _selectedIndex = Math.Clamp(selected, 0, Math.Max(0, Chips.Count - 1));
        foreach (var chip in Chips)
        {
            chip.IsSelected = chip.Index == _selectedIndex;
            chip.PropertyChanged += OnChipChanged;
        }
    }

    public ObservableCollection<Chip> Chips { get; }

    /// <summary>Raised with the new index when the user picks another chip.</summary>
    public event Action<int>? Changed;

    public int SelectedIndex
    {
        get => _selectedIndex;
        set
        {
            if (value < 0 || value >= Chips.Count || value == _selectedIndex)
            {
                return;
            }
            _selectedIndex = value;
            foreach (var chip in Chips)
            {
                chip.IsSelected = chip.Index == value;
            }
            OnPropertyChanged();
            Changed?.Invoke(value);
        }
    }

    public string SelectedLabel => Chips.Count > 0 ? Chips[_selectedIndex].Label : "";

    private void OnChipChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (sender is Chip { IsSelected: true } chip)
        {
            SelectedIndex = chip.Index;
        }
    }
}
