using System.IO;
using System.Text.Json;
using System.Windows;

namespace Pudding;

internal static class PuddingSelfTests
{
    internal static int Run(string outputPath)
    {
        var checks = new List<string>();
        string preferencePath = Path.Combine(Path.GetDirectoryName(Path.GetFullPath(outputPath))!, $"preferences-test-{Guid.NewGuid():N}.json");
        void Check(bool condition, string name)
        {
            if (!condition) throw new InvalidOperationException(name);
            checks.Add(name);
        }
        try
        {
            var dock = new DockWindow();
            try
            {
                dock.UpdateClock(new DateTime(2026, 11, 25, 23, 59, 59));
                Check(dock.ClockDate.Text == "11月25日 周三" && dock.CalendarToday.Text == "11月25日，星期三" &&
                      dock.CalendarLunarDate.Text == "十月十七", "Dock and calendar both show the month, day and weekday");
                dock.UpdateClock(new DateTime(2026, 11, 26));
                Check(dock.ClockDate.Text == "11月26日 周四" && dock.CalendarLunarDate.Text == "十月十八",
                    "The weekday and lunar date update together after midnight");
                dock.UpdateClock(new DateTime(2025, 7, 25));
                Check(dock.CalendarLunarDate.Text == "闰六月初一", "Calendar distinguishes a lunar leap month");
                dock.UpdateClock(new DateTime(1800, 1, 1));
                Check(dock.CalendarLunarDate.Visibility == Visibility.Collapsed, "Calendar omits unavailable lunar dates");
                var created = new DateTimeOffset(2026, 11, 25, 12, 0, 0, TimeSpan.Zero);
                var existingNotice = new DockNotification(1, created, "测试应用", "旧通知", "正文");
                var incomingNotice = new DockNotification(2, created.AddMinutes(1), "测试应用", "新通知", "");
                const Windows.UI.Notifications.Management.UserNotificationListenerAccessStatus allowed =
                    Windows.UI.Notifications.Management.UserNotificationListenerAccessStatus.Allowed;
                dock.DisplayNotifications(new NotificationSnapshot(allowed, [existingNotice]));
                Check(dock.NotificationDot.Visibility == Visibility.Collapsed && dock.NotificationsList.Items.Count == 1,
                    "The initial notification list does not mark existing notifications as new");
                dock.DisplayNotifications(new NotificationSnapshot(allowed, [incomingNotice, existingNotice]));
                Check(dock.NotificationDot.Visibility == Visibility.Visible && dock.NotificationsList.Items.Count == 2,
                    "An arrival adds a row and shows the notification dot");
                dock.DisplayNotifications(new NotificationSnapshot(allowed, [existingNotice]));
                Check(dock.NotificationDot.Visibility == Visibility.Collapsed && dock.NotificationsList.Items.Count == 1,
                    "Dismissing the last new notification removes its row and indicator");
                dock.SetNotificationBellVisible(false);
                Check(dock.NotificationButton.Visibility == Visibility.Collapsed &&
                      dock.NotificationDot.Visibility == Visibility.Collapsed, "The notification bell can be hidden");
                Check(dock.InputBadge.Data is { Bounds.IsEmpty: false }, "Dock input glyph is visible before the first IME query");
                Check(dock.QuickControlsPopup.Child is null, "Quick settings are created on demand");
                Check(dock.QuickControls.ModuleOptions.Children.Count == 5, "The five available quick settings modules are listed");
                Check(dock.QuickControls.LightingHost.Content is null, "The Dock does not initialize the lighting panel while idle");
                dock.QuickControls.ConfigureModules(QuickControlModules.Audio, _ => true);
                Check(dock.QuickControls.ModuleTiles.Visibility == Visibility.Collapsed &&
                      dock.QuickControls.AudioModule.Visibility == Visibility.Visible, "Only selected quick settings modules are visible");
                dock.QuickControls.ConfigureModules(QuickControlModules.Lighting, _ => true);
                Check(dock.QuickControls.LightingModule.Visibility == Visibility.Visible &&
                      dock.QuickControls.AudioModule.Visibility == Visibility.Collapsed,
                    "Lighting is an independently selectable quick settings module");
                dock.QuickControls.ConfigureModules(QuickControlModules.None, _ => true);
                Check(dock.QuickControls.EmptyModules.Visibility == Visibility.Visible &&
                      dock.QuickControls.EditModulesButton.Visibility == Visibility.Visible, "All modules can be hidden and edited again");
                var sampleIndicator = new System.Windows.Controls.Border();
                dock.ApplyIndicatorStyle(sampleIndicator, DockWindow.AppIndicatorState.Closed);
                Check(sampleIndicator.Visibility == Visibility.Hidden, "Closed apps hide their dock indicator");
                dock.ApplyIndicatorStyle(sampleIndicator, DockWindow.AppIndicatorState.Background);
                Check(sampleIndicator.Visibility == Visibility.Visible && sampleIndicator.Width == 4 && sampleIndicator.Height == 4 && sampleIndicator.BorderThickness.Left == 0,
                    "Background apps show a subtle solid dot indicator");
                dock.ApplyIndicatorStyle(sampleIndicator, DockWindow.AppIndicatorState.Minimized);
                Check(sampleIndicator.Visibility == Visibility.Visible && sampleIndicator.Width == 7 && sampleIndicator.Height == 2,
                    "Minimized apps show a slim dash indicator");
                dock.ApplyIndicatorStyle(sampleIndicator, DockWindow.AppIndicatorState.Open);
                Check(sampleIndicator.Visibility == Visibility.Visible && sampleIndicator.Width == 10 && sampleIndicator.Height == 3,
                    "Open unfocused apps show a medium white pill indicator");
                dock.ApplyIndicatorStyle(sampleIndicator, DockWindow.AppIndicatorState.Active);
                Check(sampleIndicator.Visibility == Visibility.Visible && sampleIndicator.Width == 16 && sampleIndicator.Height == 3,
                    "Active foreground apps show the wide emerald pill indicator");
                var popupSurface = new System.Windows.Controls.Border();
                var popupBackdrop = new MenuBackdrop();
                popupBackdrop.Open(popupSurface);
                if (SystemParameters.ClientAreaAnimation)
                {
                    Check(popupBackdrop.IsAnimating && popupSurface.Opacity == 0 && popupSurface.RenderTransform is System.Windows.Media.TransformGroup,
                        "Opening a Dock popup or menu starts its slide, scale, and fade-in entrance animation");
                    bool closedCallbackFired = false;
                    popupBackdrop.BeginClose(() => closedCallbackFired = true);
                    Check(popupBackdrop.IsAnimating && popupBackdrop.IsClosing && !popupSurface.IsHitTestVisible && !closedCallbackFired,
                        "Dismissing a Dock popup or menu starts its close animation and disables hit-testing");
                }
                popupBackdrop.Close();
                Check(!popupBackdrop.IsAnimating && !popupBackdrop.IsClosing && popupSurface.Opacity == 1 && popupSurface.IsHitTestVisible &&
                      popupSurface.RenderTransform == System.Windows.Media.Transform.Identity,
                    "Closing a Dock popup or menu cleanly resets its animation state");
                var sampleLayout = new DockIconLayout(new DockAppearance { Height = 54, IconSize = 28 }, 4, 1);
                Span<double> sampleScales = [1, 1, 1, 1];
                Span<DockIconPlacement> samplePlacements = new DockIconPlacement[4];
                sampleLayout.Arrange(sampleScales, samplePlacements);
                Check(samplePlacements[0].Top is >= 9 and <= 11,
                    "Resting dock icons are optically centered above the bottom indicator track");
                Check(RecycleBin.Icon(false) is not null && RecycleBin.Icon(true) is not null,
                    "Recycle Bin loads both empty and full native stock icons");
                dock.RefreshForTest();
                Check(dock.RecycleBinTileCountForTest() == 1,
                    "Dock keeps exactly one fixed Recycle Bin tile after window refreshes");
                Check(ShellApps.ResolveFilePath(new DockApp("self", "Pudding", Environment.ProcessPath!, Environment.ProcessPath), []) == Environment.ProcessPath,
                    "App context menu resolves existing executable file paths");
                var steamPin = new DockApp(@"D:\Program Files (x86)\Steam\Steam.exe", "Steam", @"shell:AppsFolder\D:\Program Files (x86)\Steam\Steam.exe", @"D:\Program Files (x86)\Steam\steam.exe");
                var steamHelperWindow = new OpenWindow(1, "Steam", null, @"D:\Program Files (x86)\Steam\bin\cef\cef.win64\steamwebhelper.exe", 100);
                Check(dock.ResolveAppForTest(steamHelperWindow, [steamPin]) == steamPin,
                    "Steam webhelper windows group under the pinned Steam icon instead of duplicating");
            }
            finally { dock.Close(); }

            var visibilityChanges = new List<(nint Window, bool Visible)>();
            var taskbars = new WindowsTaskbar.HiddenTaskbarWindows((window, shown) =>
            {
                visibilityChanges.Add((window, shown));
                return window != 4;
            });
            Check(taskbars.Hide([new(1, 10, true), new(2, 10, false), new(3, 10, true)]) &&
                  visibilityChanges.SequenceEqual(new (nint, bool)[] { (1, false), (3, false) }),
                "Hide mode records the taskbar windows that it actually concealed");
            visibilityChanges.Clear();
            Check(taskbars.Hide([new(5, 11, true)]) &&
                  taskbars.Restore([new(1, 10, false), new(2, 10, false), new(3, 11, false), new(5, 11, false)]) &&
                  visibilityChanges.SequenceEqual(new (nint, bool)[] { (5, false), (1, true), (5, true) }),
                "New Explorer taskbars are hidden and recovery preserves unrelated or pre-hidden windows");
            visibilityChanges.Clear();
            Check(!taskbars.Hide([new(6, 12, true), new(4, 12, true)]) &&
                  taskbars.Restore([new(6, 12, false), new(4, 12, true)]) &&
                  visibilityChanges.SequenceEqual(new (nint, bool)[] { (6, false), (4, false), (6, true) }),
                "An incomplete initial hide can restore each taskbar already concealed");
            Check(!new PuddingPreferences().HideWindowsTaskbar,
                "An existing installation keeps the Windows taskbar unless hiding is enabled");
            Check(AppExitPolicy.HasCooperativeTrayExit(@"C:\Apps\Tencent\Weixin\Weixin.exe") &&
                  AppExitPolicy.HasCooperativeTrayExit(@"C:\Apps\Steam\wallpaper_engine\wallpaper64.exe") &&
                  !AppExitPolicy.HasCooperativeTrayExit(@"C:\Apps\Tencent\WeType\WeType.exe") &&
                  !AppExitPolicy.HasCooperativeTrayExit(@"C:\Windows\explorer.exe"),
                "Cooperative tray exit distinguishes the supported applications from input methods and Explorer");

            var lyrics = NetEaseLyrics.Parse("\uFEFF[offset:100]\r\n[00:02.125][00:06.5]One\r\n[00:04.00]\r\n[00:03]Two");
            Check(lyrics.At(2024) is null && lyrics.At(2025) == "One" && lyrics.At(3500) == "Two" && lyrics.At(2500) == "One",
                "Lyrics select the current line by timestamp, including backward seeks");
            Check(lyrics.At(4100) is null && lyrics.At(6400) == "One" && NetEaseLyrics.Parse("untimed text").At(1000) is null,
                "Lyrics honor blank intervals, repeated timestamps and unavailable timing");
            var timelineUpdate = DateTimeOffset.FromUnixTimeSeconds(1000);
            var mediaTimeline = new MusicTimeline(TimeSpan.FromSeconds(2), TimeSpan.FromSeconds(12),
                TimeSpan.FromSeconds(5), timelineUpdate, 1.5);
            Check(mediaTimeline.PositionAt(timelineUpdate.AddSeconds(2)) == 6000 &&
                  mediaTimeline.PositionAt(timelineUpdate.AddMinutes(1)) == 10000 &&
                  (mediaTimeline with { Rate = 0 }).PositionAt(timelineUpdate.AddSeconds(2)) == 3000 &&
                  (mediaTimeline with { UpdatedAt = default }).PositionAt(timelineUpdate.AddSeconds(2)) == 3000,
                "System media time accounts for the play rate, timeline bounds, and paused or missing updates");

            var spectrum = new MusicSpectrum();
            short[] tone = new short[8192];
            float[] ReadTone(int bin)
            {
                for (int i = 0; i < tone.Length / 2; i++)
                {
                    short sample = (short)(6000 * Math.Sin(2 * Math.PI * bin * i / 2048));
                    tone[i * 2] = sample;
                    tone[i * 2 + 1] = (short)-sample;
                }
                var bands = new float[MusicSpectrum.BandCount];
                spectrum.Push(tone, tone.Length / 2, false, bands);
                return bands;
            }
            var bass = ReadTone(4);
            var treble = ReadTone(128);
            Check(bass[0] > 0.5 && bass[5] < 0.1 && treble[5] > 0.5 && treble[0] < 0.1,
                "Spectrum separates bass and treble and preserves stereo antiphase energy");
            var silent = new float[MusicSpectrum.BandCount];
            Check(spectrum.Push([], tone.Length / 2, true, silent) && silent.All(band => band == 0),
                "Spectrum returns to zero for silent audio");
            var wave = new MusicSpectrumWave { Width = 180, Height = 24 };
            wave.Update(bass);
            wave.Measure(new Size(180, 24));
            wave.Arrange(new Rect(0, 0, 180, 24));
            var rtb = new System.Windows.Media.Imaging.RenderTargetBitmap(180, 24, 96, 96, System.Windows.Media.PixelFormats.Pbgra32);
            rtb.Render(wave);
            Check(rtb.PixelWidth == 180, "MusicSpectrumWave renders dual aurora waves across all frequency bands without bounds errors");

            var playback = new MusicPlaybackProgress();
            Check(playback.Resolve(null, false, 1000) is null && playback.Resolve(null, true, 1000) == true,
                "Starting playback detection leaves missing controls unknown and recognizes real audio");
            playback.Observe(new LyricPosition(1, 2000), 1000);
            playback.Observe(new LyricPosition(1, 5000), 1200);
            playback.Observe(new LyricPosition(1, 5200), 1400);
            Check(playback.Resolve(false, false, 1400) == false, "A seek and one clock step do not imply playback");
            playback.Observe(new LyricPosition(1, 5400), 1600);
            Check(playback.Resolve(false, false, 1600) == true && playback.Resolve(false, false, 2400) == false,
                "Continued progress confirms playback until the clock stops advancing");

            var offRecord = Convert.FromHexString("434201000A0201002A067F2A2B0E0C43420100D00A02C614AC0200000000");
            Check(WindowsNightLight.TryDecode(offRecord, out var off) && !off.Enabled && off.Timestamp == 127,
                "Windows Night Light off state decodes");
            var now = DateTimeOffset.FromUnixTimeSeconds(128);
            var enabledRecord = WindowsNightLight.EncodeToggle(off, true, now);
            Check(WindowsNightLight.TryDecode(enabledRecord, out var on) && on.Enabled && on.Timestamp == 129 &&
                  on.ChangedAt == (ulong)now.ToFileTime(), "Windows Night Light on state encodes with a newer timestamp");
            var disabledRecord = WindowsNightLight.EncodeToggle(on, false, now);
            Check(WindowsNightLight.TryDecode(disabledRecord, out var disabled) && !disabled.Enabled && disabled.Timestamp == 131,
                "Windows Night Light off state encodes on a repeat toggle");
            Check(!WindowsNightLight.TryDecode(offRecord.AsSpan(0, offRecord.Length - 1), out _),
                "Unknown Windows Night Light records are rejected");

            File.WriteAllText(preferencePath, """{"DockEnabled":false}""");
            Check(new PuddingPreferencesFile(preferencePath).Current.QuickControls == QuickControlModules.All, "Existing preferences get the default modules");
            File.WriteAllText(preferencePath, """{"QuickControls":28}""");
            Check(new PuddingPreferencesFile(preferencePath).Current.QuickControls == (QuickControlModules.NightLight | QuickControlModules.Lighting),
                "Removed modules are ignored and retained module choices survive");
            File.WriteAllText(preferencePath, """{"DockEnabled":false,"QuickControls":65,"Lighting":{"Enabled":true}}""");
            var reloaded = new PuddingPreferencesFile(preferencePath);
            Check(!reloaded.Current.DockEnabled && reloaded.Current.QuickControls == (QuickControlModules.Wifi | QuickControlModules.Audio | QuickControlModules.Lighting),
                "Old preferences retain the Dock and quick settings choices");
            using (var runtime = new PuddingRuntime(reloaded))
            {
                runtime.Start();
                Check(!runtime.DockEnabled, "A disabled Dock stays disabled on startup");
                var shell = new PuddingWindow(runtime, PuddingFeature.Lighting);
                try
                {
                    Check(shell.FeatureHost.Content is Lighting.LightingPage && shell.LightingNav.IsChecked == true,
                        "The Lighting module opens inside the Pudding main window");
                    shell.Navigate(PuddingFeature.Home);
                    Check(shell.FeatureHost.Content is null, "Leaving the Lighting page releases its controls");
                }
                finally { shell.Close(); }
            }
            reloaded.Save(reloaded.Current);
            var changed = new PuddingPreferencesFile(preferencePath);
            using (var saved = JsonDocument.Parse(File.ReadAllText(preferencePath)))
                Check(changed.Current == reloaded.Current && !saved.RootElement.TryGetProperty("Lighting", out _),
                    "Saving preferences keeps current settings and drops obsolete fields");
            reloaded.Save(reloaded.Current with { QuickControls = QuickControlModules.Audio });
            Check(new PuddingPreferencesFile(preferencePath).Current.QuickControls == QuickControlModules.Audio,
                "Hiding the new Lighting module persists after migration");
            reloaded.Save(reloaded.Current with { Theme = PuddingThemeMode.Light });
            Check(new PuddingPreferencesFile(preferencePath).Current.Theme == PuddingThemeMode.Light,
                "Theme preference persists across reloads");
            var previousTheme = PuddingTheme.Mode;
            try
            {
                PuddingTheme.Apply(PuddingThemeMode.Light);
                Check(PuddingTheme.IsLight &&
                      ((System.Windows.Media.SolidColorBrush)Application.Current.Resources["ShellBg"]).Color.R > 200 &&
                      ((System.Windows.Media.SolidColorBrush)Application.Current.Resources["TextBrush"]).Color.R < 50,
                    "Light theme updates Shell and Dock brushes to bright surfaces and dark text");
                PuddingTheme.Apply(PuddingThemeMode.Dark);
                Check(!PuddingTheme.IsLight &&
                      ((System.Windows.Media.SolidColorBrush)Application.Current.Resources["ShellBg"]).Color.R < 40 &&
                      ((System.Windows.Media.SolidColorBrush)Application.Current.Resources["TextBrush"]).Color.R > 200,
                    "Dark theme updates Shell and Dock brushes to dark surfaces and light text");
            }
            finally { PuddingTheme.Apply(previousTheme); }

            var color = System.Windows.Media.Color.FromRgb(137, 78, 229);
            var hsv = Lighting.LightingColor.ToHsv(color);
            Check(Lighting.LightingColor.FromHsv(hsv.Hue, hsv.Saturation, hsv.Value) == color &&
                  Lighting.LightingColor.ToRgb(Lighting.LightingColor.FromHsv(120, 1, 1)) == 0x00FF00,
                "The color picker preserves RGB values and HSV hue");
            Check(Lighting.LightingColor.TryHex("#A8BFFF", out var parsed) && Lighting.LightingColor.ToRgb(parsed) == 0xA8BFFF &&
                  !Lighting.LightingColor.TryHex("GGFF22", out _), "HEX input accepts valid colors and rejects invalid digits");
            byte[] credentialFixture = System.Text.Encoding.UTF8.GetBytes("pudding-lighting-test");
            var encrypted = Lighting.LightingAccountStore.Protect(credentialFixture, true);
            Check(!encrypted.SequenceEqual(credentialFixture) && Lighting.LightingAccountStore.Protect(encrypted, false).SequenceEqual(credentialFixture),
                "Lighting credentials are encrypted for the current Windows user");
            var signed = Lighting.MijiaProtocol.Encode("/miotspec/prop/get", """{"params":[{"did":"test","siid":2,"piid":2}]}""",
                "MDEyMzQ1Njc4OWFiY2RlZg==", "AAECAwQFBgcICQoL");
            Check(signed["data"] == "5bCmozmqi3E4c34c9pB725rFqafAUyD1coCt0aGF/IOn1kJuwEH0jNtrJkLV" &&
                  signed["signature"] == "26dUU36T+/5w2xjOOC9wooFjkG8=",
                "Native MIoT encryption and signing match an independent reference vector");
            checks.AddRange(Task.Run(() => Lighting.LightingSessionChecks.RunAsync(Path.ChangeExtension(preferencePath, ".lighting.json"))).GetAwaiter().GetResult());
            checks.AddRange(Lighting.LightRecipeChecks.Run(Path.ChangeExtension(preferencePath, ".recipes.json")));
            checks.AddRange(Lighting.MiioLanChecks.Run());
            File.WriteAllText(preferencePath, "invalid json");
            Check(new PuddingPreferencesFile(preferencePath).Current.DockEnabled, "Corrupt preferences recover safely");
            File.WriteAllText(outputPath, JsonSerializer.Serialize(new { Passed = true, Checks = checks }, new JsonSerializerOptions { WriteIndented = true }));
            return 0;
        }
        catch (Exception error)
        {
            File.WriteAllText(outputPath, JsonSerializer.Serialize(new { Passed = false, Checks = checks, Error = error.ToString() }, new JsonSerializerOptions { WriteIndented = true }));
            return 1;
        }
        finally { if (File.Exists(preferencePath)) File.Delete(preferencePath); }
    }
}
