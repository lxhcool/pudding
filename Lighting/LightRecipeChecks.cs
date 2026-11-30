using System.IO;

namespace Pudding.Lighting;

internal static class LightRecipeChecks
{
    internal static IReadOnlyList<string> Run(string path)
    {
        var checks = new List<string>();
        void Check(bool value, string name) { if (!value) throw new InvalidOperationException(name); checks.Add(name); }
        var device = new LightDevice("test", "Test", "test.light", "spec", true);
        var props = new Dictionary<string, LightProperty>
        {
            ["brightness"] = new("brightness", 2, 2, true, true, 1, 100, 1, []),
            ["color"] = new("color", 2, 4, true, true, 1, 16777215, 1, []),
            ["color-temperature"] = new("color-temperature", 2, 3, true, true, 1800, 6500, 1, [])
        };
        var snapshot = new LightSnapshot(device, props, new Dictionary<string, System.Text.Json.JsonElement>());
        try
        {
            var breathe = new LightRecipe { Name = "呼吸", Effect = LightEffect.Breathe, Colors = ["#FFAA77"], Brightness = 60, MinimumBrightness = 10, PeriodSeconds = 12 }.Normalize();
            Check((int)breathe.Frame(snapshot, 0)["brightness"] == 10 && (int)breathe.Frame(snapshot, 6)["brightness"] == 60 && (int)breathe.Frame(snapshot, 12)["brightness"] == 10, "Breathing has continuous endpoints and the selected brightness range");
            var gradient = breathe with { Effect = LightEffect.Gradient, Colors = ["#FF0000", "#0000FF"] };
            Check((int)gradient.Frame(snapshot, 0)["color"] == 0xFF0000 && (int)gradient.Frame(snapshot, 6)["color"] == 0x0000FF && (int)gradient.Frame(snapshot, 12)["color"] == 0xFF0000, "A gradient visits both colors and loops without an endpoint jump");
            var cycle = gradient with { Effect = LightEffect.Cycle, Colors = ["#FF0000", "#00FF00", "#0000FF"] };
            Check((int)cycle.Frame(snapshot, 4)["color"] == 0x00FF00 && (int)cycle.Frame(snapshot, 8)["color"] == 0x0000FF, "Color cycling follows the saved palette in order");
            Check((int)(cycle with { Effect = LightEffect.Gradient }).Frame(snapshot, 3)["color"] == 0x00FF00,
                "Multi-color gradients include intermediate palette colors");
            Check((breathe with { White = true, Colors = [] }).Normalize().Supports(snapshot), "White light recipes do not require an unused RGB palette");
            Check((breathe with { Effect = LightEffect.Static, Brightness = 1, PeriodSeconds = 0, Temperature = 0 }).Normalize().Brightness == 1,
                "Static color recipes ignore hidden dynamic timing and temperature fields");
            Check(LightRecipeStore.Defaults.All(r => r.Normalize().Supports(snapshot)), "All bundled light recipes validate against supported color and temperature controls");
            var store = new LightRecipeStore(path);
            var saved = store.Save(breathe);
            var loaded = new LightRecipeStore(path).All.Single(r => r.Id == saved.Id);
            Check(loaded.Name == saved.Name && loaded.PeriodSeconds == 12 && loaded.Colors.SequenceEqual(saved.Colors), "Custom light designs persist their palette, timing and brightness");
            store.Remove(saved.Id); store.UndoRemove();
            Check(new LightRecipeStore(path).All.Any(r => r.Id == saved.Id), "Removing a light recipe can be undone");
            File.WriteAllText(path, "invalid json");
            Check(new LightRecipeStore(path).All.Count >= LightRecipeStore.Defaults.Count, "Damaged preset files recover from a backup or bundled defaults");
            return checks;
        }
        finally { foreach (var file in new[] { path, path + ".bak" }) if (File.Exists(file)) File.Delete(file); }
    }
}
