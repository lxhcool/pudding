using System.Windows;
using System.Windows.Media;
using Microsoft.Win32;

namespace Pudding;

internal enum PuddingThemeMode
{
    System,
    Dark,
    Light
}

internal static class PuddingTheme
{
    private const string PersonalizeKey = @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    private static bool _watchingSystem;
    internal static PuddingThemeMode Mode { get; private set; } = PuddingThemeMode.System;
    internal static bool IsLight { get; private set; }
    internal static event Action? Changed;

    internal static bool IsSystemLight()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(PersonalizeKey);
            if (key?.GetValue("AppsUseLightTheme") is int appsLight)
                return appsLight != 0;
            if (key?.GetValue("SystemUsesLightTheme") is int systemLight)
                return systemLight != 0;
        }
        catch (Exception error) when (error is System.Security.SecurityException or UnauthorizedAccessException or System.IO.IOException) { }
        return false;
    }

    internal static void StartWatchingSystem()
    {
        if (_watchingSystem)
            return;
        _watchingSystem = true;
        SystemEvents.UserPreferenceChanged += OnUserPreferenceChanged;
    }

    internal static void StopWatchingSystem()
    {
        if (!_watchingSystem)
            return;
        _watchingSystem = false;
        SystemEvents.UserPreferenceChanged -= OnUserPreferenceChanged;
    }

    private static void OnUserPreferenceChanged(object? sender, UserPreferenceChangedEventArgs e)
    {
        if (Mode != PuddingThemeMode.System || e.Category is not (UserPreferenceCategory.General or UserPreferenceCategory.Color))
            return;

        var app = Application.Current;
        if (app is null)
            return;

        app.Dispatcher.BeginInvoke(() =>
        {
            if (Mode == PuddingThemeMode.System)
                Apply(PuddingThemeMode.System);
        });
    }

    internal static void Apply(PuddingThemeMode mode)
    {
        Mode = Enum.IsDefined(mode) ? mode : PuddingThemeMode.System;
        bool light = Mode switch
        {
            PuddingThemeMode.Light => true,
            PuddingThemeMode.Dark => false,
            _ => IsSystemLight()
        };
        IsLight = light;

        var resources = Application.Current?.Resources;
        if (resources is not null)
        {
            if (light)
                ApplyLightPalette(resources);
            else
                ApplyDarkPalette(resources);
        }

        Changed?.Invoke();
    }

    internal static Color DockGlassTint(Color darkFallback) =>
        IsLight ? Color.FromArgb(145, 245, 247, 251) : Color.FromArgb((byte)Math.Round(darkFallback.A * 0.28), darkFallback.R, darkFallback.G, darkFallback.B);

    internal static Color DockBackdropFallback(Color darkFallback) =>
        IsLight ? Color.FromArgb(218, 244, 246, 250) : darkFallback;

    internal static Color StatusPopupTint(Color darkFallback) =>
        IsLight ? Color.FromArgb(232, 246, 248, 252) : Color.FromArgb(Math.Max(darkFallback.A, (byte)176), darkFallback.R, darkFallback.G, darkFallback.B);

    internal static Color MenuGlassTint() =>
        IsLight ? Color.FromArgb(214, 248, 250, 253) : Color.FromArgb(186, 22, 24, 28);

    private static void ApplyDarkPalette(ResourceDictionary resources)
    {
        // ShellTheme.xaml
        SetColor(resources, "ShellBg", 0xFF, 0x14, 0x14, 0x16);
        SetColor(resources, "ShellSidebar", 0xFF, 0x18, 0x18, 0x1B);
        SetColor(resources, "ShellSurface", 0xFF, 0x1E, 0x1E, 0x22);
        SetColor(resources, "ShellElevated", 0xFF, 0x25, 0x25, 0x2B);
        SetColor(resources, "ShellHover", 0xFF, 0x2C, 0x2C, 0x34);
        SetColor(resources, "ShellSelected", 0xFF, 0x32, 0x32, 0x3C);
        SetColor(resources, "ShellBorder", 0xFF, 0x2B, 0x2B, 0x33);
        SetColor(resources, "ShellDivider", 0xFF, 0x26, 0x26, 0x2D);
        SetColor(resources, "ShellText", 0xFF, 0xF4, 0xF4, 0xF6);
        SetColor(resources, "ShellQuiet", 0xFF, 0x98, 0x98, 0xA4);
        SetColor(resources, "ShellMuted", 0xFF, 0x6D, 0x6D, 0x79);
        SetColor(resources, "ShellAccent", 0xFF, 0x34, 0xD3, 0x99);
        SetColor(resources, "ShellAccentFill", 0xFF, 0x10, 0xB9, 0x81);
        SetColor(resources, "ShellAccentSoft", 0xFF, 0x13, 0x33, 0x29);
        SetColor(resources, "ShellSuccess", 0xFF, 0x34, 0xD3, 0x99);
        SetColor(resources, "ShellSuccessSoft", 0xFF, 0x13, 0x33, 0x29);
        SetColor(resources, "ShellDanger", 0xFF, 0xF8, 0x71, 0x71);
        SetColor(resources, "ShellDangerSoft", 0xFF, 0x35, 0x1C, 0x20);
        SetColor(resources, "ShellDangerBorder", 0xFF, 0x5C, 0x28, 0x2E);
        SetColor(resources, "ShellControlBg", 0xFF, 0x27, 0x27, 0x2E);
        SetColor(resources, "ShellControlBorder", 0xFF, 0x36, 0x36, 0x40);
        SetColor(resources, "ShellControlHoverBg", 0xFF, 0x31, 0x31, 0x3A);
        SetColor(resources, "ShellControlHoverBorder", 0xFF, 0x48, 0x48, 0x55);
        SetColor(resources, "ShellNavHoverBg", 0xFF, 0x22, 0x22, 0x28);
        SetColor(resources, "ShellNavSelectedBg", 0xFF, 0x25, 0x25, 0x2D);
        SetColor(resources, "ShellNavSelectedBorder", 0xFF, 0x32, 0x32, 0x3D);
        SetColor(resources, "ShellSegmentHoverBg", 0xFF, 0x25, 0x25, 0x2C);
        SetColor(resources, "ShellSegmentSelectedBg", 0xFF, 0x2F, 0x2F, 0x38);
        SetColor(resources, "ShellSegmentSelectedBorder", 0xFF, 0x3E, 0x3E, 0x4A);
        SetColor(resources, "ShellTrackBg", 0xFF, 0x35, 0x35, 0x3F);
        SetColor(resources, "ShellTrackBorder", 0xFF, 0x45, 0x45, 0x52);
        SetColor(resources, "ShellTrackHoverBorder", 0xFF, 0x5C, 0x5C, 0x6C);
        SetColor(resources, "ShellThumbFill", 0xFF, 0xD4, 0xD4, 0xDC);
        SetColor(resources, "ShellScrollThumb", 0xFF, 0x3E, 0x3E, 0x49);
        SetColor(resources, "ShellScrollThumbHover", 0xFF, 0x57, 0x57, 0x66);
        SetColor(resources, "ShellBadgeBg", 0xFF, 0x23, 0x23, 0x2B);
        SetColor(resources, "ShellBadgeBorder", 0xFF, 0x30, 0x30, 0x3A);
        SetColor(resources, "ShellCaptionGlyph", 0xFF, 0xA8, 0xA8, 0xB4);
        SetColor(resources, "ShellCaptionCloseGlyph", 0xFF, 0xD4, 0xD4, 0xDC);
        SetColor(resources, "ShellLightingBadgeBg", 0xFF, 0x2E, 0x26, 0x1A);

        // App.xaml (Dock & Popups)
        SetColor(resources, "PanelBrush", 0xE8, 0x19, 0x1B, 0x1F);
        SetColor(resources, "TextBrush", 0xFF, 0xF4, 0xF5, 0xF7);
        SetColor(resources, "MutedBrush", 0xFF, 0xA8, 0xAC, 0xB5);
        SetColor(resources, "DockMenuBrush", 0xE6, 0x1A, 0x1C, 0x20);
        SetColor(resources, "DockControlAccent", 0xFF, 0xE6, 0xE7, 0xEB);
        SetColor(resources, "DockControlSelection", 0x20, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockActiveIndicatorBrush", 0xFF, 0x34, 0xD3, 0x99);
        SetColor(resources, "DockOpenIndicatorBrush", 0xDC, 0xEC, 0xEF, 0xF4);
        SetColor(resources, "DockMinimizedIndicatorBrush", 0x7C, 0xD0, 0xD6, 0xE0);
        SetColor(resources, "DockBackgroundIndicatorBrush", 0x8C, 0x9B, 0xA6, 0xB8);
        SetColor(resources, "DockStatusPopupBrush", 0xCC, 0x1A, 0x1C, 0x20);
        SetColor(resources, "DockStatusHoverBrush", 0x14, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockStatusSelectionBrush", 0x1E, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockStatusRuleBrush", 0x18, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockStatusIndicatorBrush", 0xFF, 0xD6, 0xD9, 0xDF);
        SetColor(resources, "DockStatusSwitchOnBrush", 0x2E, 0x10, 0xB9, 0x81);
        SetColor(resources, "InputMenuBadgeBrush", 0x12, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "InputMenuBadgeBorderBrush", 0x14, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "InputMenuBadgeTextBrush", 0xFF, 0xC6, 0xCA, 0xD2);
        SetColor(resources, "InputMenuActiveBadgeBrush", 0x28, 0x10, 0xB9, 0x81);
        SetColor(resources, "InputMenuActiveBadgeBorderBrush", 0x48, 0x34, 0xD3, 0x99);
        SetColor(resources, "InputMenuActiveBadgeTextBrush", 0xFF, 0xA7, 0xF3, 0xD0);
        SetColor(resources, "InputMenuActiveTextBrush", 0xFF, 0xF7, 0xFA, 0xF8);
        SetColor(resources, "InputMenuSubtitleBrush", 0xFF, 0x9D, 0xA2, 0xAC);
        SetColor(resources, "DockHoverBrush", 0x1A, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockPressedBrush", 0x26, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockButtonPressBrush", 0x16, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockMenuHighlightBrush", 0x1C, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockMenuSeparatorBrush", 0x1D, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockDangerHighlightBrush", 0x26, 0xF8, 0x71, 0x71);
        SetColor(resources, "DockDangerTextBrush", 0xFF, 0xFC, 0xA5, 0xA5);
        SetColor(resources, "DockClockTimeBrush", 0xFF, 0xE6, 0xE3, 0xE9);
        SetColor(resources, "DockClockDateBrush", 0xFF, 0xBD, 0xB8, 0xC4);
        SetColor(resources, "DockModuleOffBg", 0x0E, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockModuleOffBorder", 0x12, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockModuleOnBg", 0x1A, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockModuleOnBorder", 0x28, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockSwitchTrackBg", 0x18, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "DockSwitchTrackBorder", 0x28, 0xFF, 0xFF, 0xFF);
        SetGlassBorder(resources, Color.FromArgb(0x38, 0xFF, 0xFF, 0xFF), Color.FromArgb(0x1C, 0xFF, 0xFF, 0xFF), Color.FromArgb(0x12, 0xFF, 0xFF, 0xFF));
    }

    private static void ApplyLightPalette(ResourceDictionary resources)
    {
        // ShellTheme.xaml (Crisp Porcelain & Alabaster Light Theme)
        SetColor(resources, "ShellBg", 0xFF, 0xF5, 0xF6, 0xF8);
        SetColor(resources, "ShellSidebar", 0xFF, 0xEC, 0xEE, 0xF2);
        SetColor(resources, "ShellSurface", 0xFF, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "ShellElevated", 0xFF, 0xF0, 0xF2, 0xF6);
        SetColor(resources, "ShellHover", 0xFF, 0xE6, 0xE9, 0xF0);
        SetColor(resources, "ShellSelected", 0xFF, 0xDD, 0xE2, 0xEC);
        SetColor(resources, "ShellBorder", 0xFF, 0xE0, 0xE4, 0xEC);
        SetColor(resources, "ShellDivider", 0xFF, 0xE6, 0xE9, 0xF0);
        SetColor(resources, "ShellText", 0xFF, 0x18, 0x1A, 0x1F);
        SetColor(resources, "ShellQuiet", 0xFF, 0x52, 0x58, 0x66);
        SetColor(resources, "ShellMuted", 0xFF, 0x7B, 0x82, 0x94);
        SetColor(resources, "ShellAccent", 0xFF, 0x05, 0x96, 0x69);
        SetColor(resources, "ShellAccentFill", 0xFF, 0x05, 0x96, 0x69);
        SetColor(resources, "ShellAccentSoft", 0xFF, 0xDC, 0xFC, 0xE7);
        SetColor(resources, "ShellSuccess", 0xFF, 0x05, 0x96, 0x69);
        SetColor(resources, "ShellSuccessSoft", 0xFF, 0xDC, 0xFC, 0xE7);
        SetColor(resources, "ShellDanger", 0xFF, 0xDC, 0x26, 0x26);
        SetColor(resources, "ShellDangerSoft", 0xFF, 0xFE, 0xE2, 0xE2);
        SetColor(resources, "ShellDangerBorder", 0xFF, 0xFC, 0xA5, 0xA5);
        SetColor(resources, "ShellControlBg", 0xFF, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "ShellControlBorder", 0xFF, 0xD5, 0xDA, 0xE4);
        SetColor(resources, "ShellControlHoverBg", 0xFF, 0xF1, 0xF3, 0xF7);
        SetColor(resources, "ShellControlHoverBorder", 0xFF, 0xC2, 0xC9, 0xD6);
        SetColor(resources, "ShellNavHoverBg", 0xFF, 0xE3, 0xE7, 0xEE);
        SetColor(resources, "ShellNavSelectedBg", 0xFF, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "ShellNavSelectedBorder", 0xFF, 0xD6, 0xDC, 0xE6);
        SetColor(resources, "ShellSegmentHoverBg", 0xFF, 0xEB, 0xEE, 0xF4);
        SetColor(resources, "ShellSegmentSelectedBg", 0xFF, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "ShellSegmentSelectedBorder", 0xFF, 0xD5, 0xDA, 0xE4);
        SetColor(resources, "ShellTrackBg", 0xFF, 0xD5, 0xDA, 0xE4);
        SetColor(resources, "ShellTrackBorder", 0xFF, 0xC2, 0xC9, 0xD6);
        SetColor(resources, "ShellTrackHoverBorder", 0xFF, 0x9F, 0xA8, 0xBA);
        SetColor(resources, "ShellThumbFill", 0xFF, 0xFF, 0xFF, 0xFF);
        SetColor(resources, "ShellScrollThumb", 0xFF, 0xC4, 0xCA, 0xD6);
        SetColor(resources, "ShellScrollThumbHover", 0xFF, 0x9F, 0xA8, 0xBA);
        SetColor(resources, "ShellBadgeBg", 0xFF, 0xE4, 0xE8, 0xF0);
        SetColor(resources, "ShellBadgeBorder", 0xFF, 0xD5, 0xDA, 0xE4);
        SetColor(resources, "ShellCaptionGlyph", 0xFF, 0x52, 0x58, 0x66);
        SetColor(resources, "ShellCaptionCloseGlyph", 0xFF, 0x2B, 0x30, 0x3B);
        SetColor(resources, "ShellLightingBadgeBg", 0xFF, 0xFE, 0xF3, 0xC7);

        // App.xaml (Frosted Light Dock & Popups)
        SetColor(resources, "PanelBrush", 0xF2, 0xF8, 0xFA, 0xFC);
        SetColor(resources, "TextBrush", 0xFF, 0x18, 0x1A, 0x1F);
        SetColor(resources, "MutedBrush", 0xFF, 0x5A, 0x61, 0x70);
        SetColor(resources, "DockMenuBrush", 0xF0, 0xF8, 0xFA, 0xFD);
        SetColor(resources, "DockControlAccent", 0xFF, 0x23, 0x27, 0x30);
        SetColor(resources, "DockControlSelection", 0x16, 0x00, 0x00, 0x00);
        SetColor(resources, "DockActiveIndicatorBrush", 0xFF, 0x10, 0xB9, 0x81);
        SetColor(resources, "DockOpenIndicatorBrush", 0xCC, 0x2B, 0x31, 0x40);
        SetColor(resources, "DockMinimizedIndicatorBrush", 0x7A, 0x3B, 0x42, 0x52);
        SetColor(resources, "DockBackgroundIndicatorBrush", 0x8C, 0x5A, 0x62, 0x73);
        SetColor(resources, "DockStatusPopupBrush", 0xE8, 0xF6, 0xF8, 0xFC);
        SetColor(resources, "DockStatusHoverBrush", 0x0E, 0x00, 0x00, 0x00);
        SetColor(resources, "DockStatusSelectionBrush", 0x16, 0x00, 0x00, 0x00);
        SetColor(resources, "DockStatusRuleBrush", 0x14, 0x00, 0x00, 0x00);
        SetColor(resources, "DockStatusIndicatorBrush", 0xFF, 0x3C, 0x42, 0x50);
        SetColor(resources, "DockStatusSwitchOnBrush", 0x24, 0x10, 0xB9, 0x81);
        SetColor(resources, "InputMenuBadgeBrush", 0x0C, 0x00, 0x00, 0x00);
        SetColor(resources, "InputMenuBadgeBorderBrush", 0x14, 0x00, 0x00, 0x00);
        SetColor(resources, "InputMenuBadgeTextBrush", 0xFF, 0x46, 0x4D, 0x5C);
        SetColor(resources, "InputMenuActiveBadgeBrush", 0x22, 0x10, 0xB9, 0x81);
        SetColor(resources, "InputMenuActiveBadgeBorderBrush", 0x48, 0x05, 0x96, 0x69);
        SetColor(resources, "InputMenuActiveBadgeTextBrush", 0xFF, 0x04, 0x78, 0x57);
        SetColor(resources, "InputMenuActiveTextBrush", 0xFF, 0x10, 0x18, 0x20);
        SetColor(resources, "InputMenuSubtitleBrush", 0xFF, 0x5A, 0x61, 0x70);
        SetColor(resources, "DockHoverBrush", 0x12, 0x00, 0x00, 0x00);
        SetColor(resources, "DockPressedBrush", 0x1E, 0x00, 0x00, 0x00);
        SetColor(resources, "DockButtonPressBrush", 0x12, 0x00, 0x00, 0x00);
        SetColor(resources, "DockMenuHighlightBrush", 0x10, 0x00, 0x00, 0x00);
        SetColor(resources, "DockMenuSeparatorBrush", 0x16, 0x00, 0x00, 0x00);
        SetColor(resources, "DockDangerHighlightBrush", 0x1E, 0xDC, 0x26, 0x26);
        SetColor(resources, "DockDangerTextBrush", 0xFF, 0xDC, 0x26, 0x26);
        SetColor(resources, "DockClockTimeBrush", 0xFF, 0x1E, 0x22, 0x2B);
        SetColor(resources, "DockClockDateBrush", 0xFF, 0x5B, 0x62, 0x72);
        SetColor(resources, "DockModuleOffBg", 0x0A, 0x00, 0x00, 0x00);
        SetColor(resources, "DockModuleOffBorder", 0x12, 0x00, 0x00, 0x00);
        SetColor(resources, "DockModuleOnBg", 0x12, 0x00, 0x00, 0x00);
        SetColor(resources, "DockModuleOnBorder", 0x1E, 0x00, 0x00, 0x00);
        SetColor(resources, "DockSwitchTrackBg", 0x18, 0x00, 0x00, 0x00);
        SetColor(resources, "DockSwitchTrackBorder", 0x24, 0x00, 0x00, 0x00);
        SetGlassBorder(resources, Color.FromArgb(0xB0, 0xFF, 0xFF, 0xFF), Color.FromArgb(0x28, 0x00, 0x00, 0x00), Color.FromArgb(0x20, 0x00, 0x00, 0x00));
    }

    private static void SetColor(ResourceDictionary resources, string key, byte a, byte r, byte g, byte b)
    {
        var color = Color.FromArgb(a, r, g, b);
        if (resources[key] is SolidColorBrush { IsFrozen: false } brush)
            brush.Color = color;
        else
            resources[key] = new SolidColorBrush(color);
    }

    private static void SetGlassBorder(ResourceDictionary resources, Color top, Color middle, Color bottom)
    {
        if (resources["DockGlassBorderBrush"] is LinearGradientBrush { IsFrozen: false, GradientStops.Count: >= 3 } gradient)
        {
            gradient.GradientStops[0].Color = top;
            gradient.GradientStops[1].Color = middle;
            gradient.GradientStops[2].Color = bottom;
            return;
        }
        resources["DockGlassBorderBrush"] = new LinearGradientBrush(
            new GradientStopCollection
            {
                new GradientStop(top, 0),
                new GradientStop(middle, 0.45),
                new GradientStop(bottom, 1)
            },
            new Point(0, 0),
            new Point(0, 1));
    }
}
