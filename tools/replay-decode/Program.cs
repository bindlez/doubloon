using MoreFortniteReplayDecompression;
using MoreFortniteReplayDecompression.Export;
using MoreFortniteReplayDecompression.TimelineEvents;
using OozSharp;

var file = args.Length > 0 ? args[0] : throw new ArgumentException("give a .replay path");
var settings = new ExportSettings();
Console.WriteLine($"default ignored groups: {settings.IgnoredExportGroups?.Count.ToString() ?? "null"}");

OodleDecompressor.Use(new OozSharpDecompressor());
var export = ReplayExporter.Read(file, settings with { CollectTimeline = true });
Console.WriteLine($"events {export.Timeline.Count}, archetypes {export.GuidToArchetype.Count}");

var groups = export.Timeline.OfType<ExportEvent>()
    .GroupBy(e => e.Type ?? e.Group?.GetType().Name ?? "<null>")
    .OrderByDescending(g => g.Count()).ToList();
Console.WriteLine($"groups seen: {groups.Count}");
foreach (var g in groups) Console.WriteLine($"  {g.Count(),5}  {g.Key}");

var archetypes = export.GuidToArchetype.Values.Select(v => v?.ToString() ?? "").Distinct().ToList();
Console.WriteLine($"distinct archetypes: {archetypes.Count}");
foreach (var a in archetypes.Where(a => a.Contains("Chest", StringComparison.OrdinalIgnoreCase) || a.Contains("Container", StringComparison.OrdinalIgnoreCase) || a.Contains("Ammo", StringComparison.OrdinalIgnoreCase)).Take(10))
    Console.WriteLine("  match: " + a);
