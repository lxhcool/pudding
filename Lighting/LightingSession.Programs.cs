using System.Diagnostics;

namespace Pudding.Lighting;

internal sealed partial class LightingSession
{
    private CancellationTokenSource? _program;
    private object? _programOwner;
    internal string? ActiveRecipeName { get; private set; }
    internal Task ApplyRecipeAsync(LightRecipe recipe)
    {
        recipe = recipe.Normalize();
        var snapshot = Snapshot ?? throw new InvalidOperationException("请先连接灯具。");
        if (!recipe.Supports(snapshot)) throw new InvalidOperationException("此灯具不支持该预设。");
        StopProgram();
        if (!recipe.Dynamic) return QueueAsync(recipe.Frame(snapshot, 0, true), false);
        var cancellation = CancellationTokenSource.CreateLinkedTokenSource(_lifetime.Token);
        var owner = new object();
        _program = cancellation; _programOwner = owner; ActiveRecipeName = recipe.Name;
        BeginInteraction(owner);
        Changed?.Invoke();
        _ = RunProgramAsync(recipe, snapshot, owner, cancellation);
        return Task.CompletedTask;
    }
    private async Task RunProgramAsync(LightRecipe recipe, LightSnapshot initial, object owner, CancellationTokenSource cancellation)
    {
        var clock = Stopwatch.StartNew();
        bool first = true;
        try
        {
            while (!cancellation.IsCancellationRequested)
            {
                double frameAt = clock.Elapsed.TotalMilliseconds;
                await QueueAsync(recipe.Frame(initial, clock.Elapsed.TotalSeconds, first), false).WaitAsync(cancellation.Token);
                first = false;
                if (Error is { } error) throw error;
                double interval = Client.MinimumSendInterval <= 80 ? 160 : 1000;
                await Task.Delay(TimeSpan.FromMilliseconds(Math.Max(10, interval - (clock.Elapsed.TotalMilliseconds - frameAt))), cancellation.Token);
            }
        }
        catch (OperationCanceledException) when (cancellation.IsCancellationRequested) { }
        catch (Exception error) { lock (_sync) Error = error; }
        finally
        {
            lock (_sync)
            {
                if (ReferenceEquals(_program, cancellation)) { _program = null; _programOwner = null; ActiveRecipeName = null; }
            }
            await EndInteractionAsync(owner);
            cancellation.Dispose();
            Changed?.Invoke();
        }
    }
    internal void StopProgram()
    {
        object? owner;
        lock (_sync)
        {
            if (_program is null) return;
            _program.Cancel(); _program = null;
            owner = _programOwner; _programOwner = null; ActiveRecipeName = null;
            _pending.Clear(); _desired.Clear(); _snapshot = VisibleSnapshot();
        }
        if (owner is not null) _ = EndInteractionAsync(owner);
        Changed?.Invoke();
    }
}
