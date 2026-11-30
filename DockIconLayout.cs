namespace Pudding;

internal readonly record struct DockIconPlacement(double Left, double Top, double Size, double HitPadding);

internal readonly record struct DockIconLayout(DockAppearance Appearance, int Count, double Density)
{
    internal const double Gap = 7;
    internal const double CellPadding = 12;
    private const double IndicatorReserve = 6;
    private double IconSize => Appearance.IconSize * Density;
    private double NormalEdge => Appearance.HorizontalPadding + CellPadding * Density / 2;
    private double NormalGap => Gap + CellPadding * Density;
    internal double Width => 2 * NormalEdge + Count * IconSize + (Count - 1) * NormalGap;
    internal double Height => Appearance.EffectiveHeight;

    internal double TargetScale(int index, double pointer)
    {
        double pitch = IconSize + NormalGap;
        double center = NormalEdge + IconSize / 2 + index * pitch;
        return Appearance.Magnification(Math.Abs(pointer - center), 1.85 * pitch);
    }

    internal void Arrange(ReadOnlySpan<double> scales, Span<DockIconPlacement> placements)
    {
        double minEdge = Math.Min(NormalEdge, 8);
        const double minGap = 8;
        int gaps = Count - 1;
        double minSpacing = 2 * minEdge + gaps * minGap;
        double normalSpacing = 2 * NormalEdge + gaps * NormalGap;
        double growthRoom = normalSpacing - minSpacing;
        double iconSize = IconSize;
        double maxGrowth = iconSize * (Appearance.HoverScale - 1);
        double totalGrowth = 0;
        for (int i = 0; i < Count; i++)
            totalGrowth += Math.Clamp(iconSize * (scales[i] - 1), 0, maxGrowth);

        // Use the spare padding first. Only cap additional growth if the row has run out of room.
        double usedGrowth = Math.Min(growthRoom, totalGrowth);
        double growthFraction = totalGrowth > 0 ? usedGrowth / totalGrowth : 1;
        double spacingFraction = growthRoom > 0 ? (growthRoom - usedGrowth) / growthRoom : 1;
        double edge = minEdge + (NormalEdge - minEdge) * spacingFraction;
        double gap = minGap + (NormalGap - minGap) * spacingFraction;
        double restTop = Math.Max(4, (Height - IndicatorReserve - iconSize) / 2);
        double left = edge;
        for (int i = 0; i < Count; i++)
        {
            double growth = Math.Clamp(iconSize * (scales[i] - 1), 0, maxGrowth) * growthFraction;
            double size = iconSize + growth;
            double lift = Math.Min(growth / 2, 6);
            double top = restTop - growth - lift;
            double hitPadding = 2 * Density * size / iconSize;
            placements[i] = new DockIconPlacement(left, top, size, hitPadding);
            left += size + gap;
        }
    }
}
