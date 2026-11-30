using System.IO;
using System.Collections.Concurrent;
using System.Net;
using System.Net.Http;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Pudding.Lighting;

internal sealed class MijiaLoginRequiredException() : Exception("登录已过期，请重新扫码连接米家。");
internal sealed record MijiaQr(byte[] Image, string PollUrl);

internal sealed class MijiaClient : IMijiaClient
{
    private readonly HttpClient _cloud = new(new HttpClientHandler { UseCookies = false, AutomaticDecompression = DecompressionMethods.All }) { Timeout = TimeSpan.FromSeconds(22) };
    private readonly HttpClient _public = new(new HttpClientHandler { AutomaticDecompression = DecompressionMethods.All }) { Timeout = TimeSpan.FromSeconds(22) };
    private readonly CookieContainer _cookies = new();
    private readonly HttpClient _login;
    private readonly SemaphoreSlim _gate = new(1, 1);
    private readonly ConcurrentDictionary<string, IReadOnlyDictionary<string, LightProperty>> _specs = new();
    private readonly MiioLanClient _lan = new();
    private readonly ConcurrentDictionary<string, bool> _localPaths = new();
    private Task? _preparing;
    private volatile bool _lastLocal;
    public double MinimumSendInterval => _lastLocal ? 80 : 180;
    public string ConnectionDescription(string id) => _localPaths.TryGetValue(id, out bool local)
        ? local ? $"本地直连 · {_lan.Latency(id):0}ms" : "米家云端"
        : _lan.HasHint(id) ? "本地优先" : "米家云端";
    public void Prime(LightSnapshot snapshot) => _specs.TryAdd(snapshot.Device.SpecType, snapshot.Properties);
    public Task PrepareAsync(CancellationToken token)
    {
        if (_lan.HasHints || _preparing is not null) return _preparing ?? Task.CompletedTask;
        return _preparing = PrepareCoreAsync(token);
    }
    private async Task PrepareCoreAsync(CancellationToken token)
    {
        try { if (HasAccount) await DevicesAsync(token); }
        catch (Exception e) when (e is HttpRequestException or IOException or JsonException or InvalidOperationException or OperationCanceledException or MijiaLoginRequiredException) { }
    }
    private JsonObject? _account;
    private bool _loaded;
    public bool HasAccount { get { LoadAccount(); return _account?["serviceToken"] is not null; } }
    private JsonObject Account => _account ?? throw new MijiaLoginRequiredException();
    private string Field(string key) => Account[key]?.ToString() ?? "";
    internal MijiaClient() => _login = new(new HttpClientHandler { CookieContainer = _cookies, AutomaticDecompression = DecompressionMethods.All }) { Timeout = TimeSpan.FromSeconds(135) };
    private void LoadAccount() { if (_loaded) return; _account = LightingAccountStore.Load(); _loaded = true; }

    public async Task<IReadOnlyList<LightDevice>> DevicesAsync(CancellationToken token)
    {
        var homes = await CloudAsync("/v2/homeroom/gethome_merged", new { fg = true, fetch_share = true, fetch_share_dev = true, fetch_cariot = true, limit = 300, app_ver = 7, plat_form = 0 }, token);
        var devices = new List<LightDevice>();
        foreach (var home in homes.GetProperty("homelist").EnumerateArray())
        {
            string start = "";
            for (int page = 0; page < 30; page++)
            {
                var result = await CloudAsync("/home/home_device_list", new
                {
                    home_owner = long.Parse(home.GetProperty("uid").ToString()), home_id = long.Parse(home.GetProperty("id").ToString()),
                    limit = 200, start_did = start, get_split_device = true, support_smart_home = true, get_cariot_device = true, get_third_device = true
                }, token);
                if (!result.TryGetProperty("device_info", out var list)) break;
                foreach (var d in list.EnumerateArray())
                {
                    string spec = Text(d, "spec_type"), model = Text(d, "model");
                    if (!spec.Contains(":device:light:", StringComparison.Ordinal) && !model.Contains(".light.", StringComparison.Ordinal)) continue;
                    _lan.Register(Text(d, "did"), Text(d, "localip"), Text(d, "token"));
                    devices.Add(new(Text(d, "did"), Text(d, "name"), model, spec,
                        !d.TryGetProperty("isOnline", out var online) || online.ValueKind == JsonValueKind.True));
                }
                string next = Text(result, "max_did");
                if (!result.TryGetProperty("has_more", out var more) || more.ValueKind != JsonValueKind.True || next.Length == 0 || next == start) break;
                start = next;
            }
        }
        return devices.DistinctBy(d => d.Id).ToArray();
    }

    public async Task<LightSnapshot> ReadAsync(LightDevice device, CancellationToken token)
    {
        var props = await PropertiesAsync(device.SpecType, token);
        var readable = props.Values.Where(p => p.Readable).ToArray();
        if (readable.Length == 0) return new(device, props, new Dictionary<string, JsonElement>());
        var parameters = readable.Select(p => new { did = device.Id, siid = p.Service, piid = p.Id }).ToArray();
        var local = await _lan.TrySendAsync(device.Id, "get_properties", parameters, token);
        if (local.HasValue && !ValidResult(local.Value, parameters.Length, true)) local = null;
        var result = local ?? await CloudAsync("/miotspec/prop/get", new { @params = parameters }, token);
        _lastLocal = _localPaths[device.Id] = local.HasValue;
        var values = new Dictionary<string, JsonElement>();
        foreach (var item in result.EnumerateArray())
        {
            if (!item.TryGetProperty("code", out var code) || code.GetInt32() != 0 || !item.TryGetProperty("value", out var value)) continue;
            var prop = readable.FirstOrDefault(p => p.Service == item.GetProperty("siid").GetInt32() && p.Id == item.GetProperty("piid").GetInt32());
            if (prop is not null) values[prop.Name] = value.Clone();
        }
        return new(device, props, values);
    }
    public async Task WriteAsync(LightSnapshot current, string property, object value, CancellationToken token)
    {
        await WriteBatchAsync(current, new Dictionary<string, object> { [property] = value }, token);
    }
    private static LightProperty Validate(LightSnapshot current, string property, object value)
    {
        if (!current.Properties.TryGetValue(property, out var prop) || !prop.Writable) throw new InvalidOperationException("此灯具不支持这项调节。");
        if (property == "on") { if (value is not bool) throw new ArgumentException("开关值无效。"); }
        else
        {
            int number = Convert.ToInt32(value);
            if (prop.Choices.Count > 0 ? !prop.Choices.Any(c => c.Value == number) : number < prop.Minimum || number > prop.Maximum || (number - prop.Minimum) % Math.Max(1, prop.Step) != 0)
                throw new ArgumentException("数值超出灯具支持的范围。");
        }
        return prop;
    }
    public async Task WriteBatchAsync(LightSnapshot current, IReadOnlyDictionary<string, object> changes, CancellationToken token)
    {
        var parameters = changes.Select(pair =>
        {
            var prop = Validate(current, pair.Key, pair.Value);
            return new { did = current.Device.Id, siid = prop.Service, piid = prop.Id, value = pair.Value };
        }).ToArray();
        var local = await _lan.TrySendAsync(current.Device.Id, "set_properties", parameters, token);
        bool accepted = local.HasValue && ValidResult(local.Value, parameters.Length, false);
        var result = accepted ? local!.Value : await CloudAsync("/miotspec/prop/set", new { @params = parameters }, token);
        _lastLocal = _localPaths[current.Device.Id] = accepted;
        if (!ValidResult(result, parameters.Length, false)) throw new InvalidOperationException("灯具未完整接受指令，请确认灯具在线后重试。");
        foreach (var reply in result.EnumerateArray())
        {
            int status = reply.GetProperty("code").GetInt32();
            if (status is not (0 or 1)) throw new InvalidOperationException($"灯具未接受指令（{status}），请确认灯具在线。");
        }
    }
    private static bool ValidResult(JsonElement result, int count, bool read)
        => result.ValueKind == JsonValueKind.Array && result.GetArrayLength() == count && result.EnumerateArray().All(r =>
            r.TryGetProperty("code", out var code) && code.TryGetInt32(out int status) && (status == 0 || !read && status == 1) && (!read || r.TryGetProperty("value", out _)));
    public async Task<LightSnapshot> SetAsync(LightSnapshot current, string property, object value, CancellationToken token)
    {
        await WriteAsync(current, property, value, token);
        LightSnapshot? readback = null;
        // Cloud acknowledgement can arrive before the device's new state.
        // Retry reads, never repeat the write or treat an old snapshot as final.
        for (int attempt = 0; attempt < 6; attempt++)
        {
            await Task.Delay(attempt == 0 ? 400 : 650, token);
            readback = await ReadAsync(current.Device, token);
            bool matches = property == "on" ? readback.Power == (bool)value : readback.Number(property) == Convert.ToInt32(value);
            if (property is "color" or "color-temperature" && readback.Number("current-color-mode") is int colorMode)
                matches &= colorMode == (property == "color" ? 1 : 2);
            if (matches) return readback;
        }
        return readback!;
    }

    private async Task<IReadOnlyDictionary<string, LightProperty>> PropertiesAsync(string type, CancellationToken token)
    {
        if (_specs.TryGetValue(type, out var cached)) return cached;
        if (string.IsNullOrWhiteSpace(type)) throw new InvalidOperationException("此灯具暂未提供可用的控制规格。");
        using var response = await _public.GetAsync("https://miot-spec.org/miot-spec-v2/instance?type=" + Uri.EscapeDataString(type), token);
        response.EnsureSuccessStatusCode();
        using var document = JsonDocument.Parse(await response.Content.ReadAsStringAsync(token));
        var result = new Dictionary<string, LightProperty>();
        foreach (var svc in document.RootElement.GetProperty("services").EnumerateArray())
        {
            if (!Text(svc, "type").Contains(":service:light:", StringComparison.Ordinal)) continue;
            foreach (var p in svc.GetProperty("properties").EnumerateArray())
            {
                string name = Text(p, "type").Split(':').ElementAtOrDefault(3) ?? "";
                if (name is not ("on" or "brightness" or "color-temperature" or "color" or "mode" or "current-color-mode")) continue;
                var access = p.GetProperty("access").EnumerateArray().Select(a => a.GetString()).ToArray();
                var range = p.TryGetProperty("value-range", out var r) ? r.EnumerateArray().Select(v => v.GetInt32()).ToArray() : [0, int.MaxValue, 1];
                var scenes = p.TryGetProperty("value-list", out var list) ? list.EnumerateArray().Select(v => new LightScene(v.GetProperty("value").GetInt32(), SceneName(Text(v, "description")))).ToArray() : [];
                result.TryAdd(name, new(name, svc.GetProperty("iid").GetInt32(), p.GetProperty("iid").GetInt32(), access.Contains("read"), access.Contains("write"), range[0], range[1], range.Length > 2 ? range[2] : 1, scenes));
            }
        }
        _specs[type] = result;
        return result;
    }

    private async Task<JsonElement> CloudAsync(string path, object payload, CancellationToken token)
    {
        LoadAccount();
        await _gate.WaitAsync(token);
        try
        {
            if (!HasAccount) throw new MijiaLoginRequiredException();
            for (int attempt = 0; attempt < 2; attempt++)
            {
                string secret = Field("ssecurity"), nonce = MijiaProtocol.Nonce();
                var encoded = MijiaProtocol.Encode(path, JsonSerializer.Serialize(payload), secret, nonce);
                using var request = new HttpRequestMessage(HttpMethod.Post, "https://api.mijia.tech/app" + path) { Content = new FormUrlEncodedContent(encoded) };
                request.Headers.TryAddWithoutValidation("User-Agent", Field("ua"));
                request.Headers.TryAddWithoutValidation("Cookie", $"cUserId={Field("cUserId")};yetAnotherServiceToken={Field("serviceToken")};serviceToken={Field("serviceToken")};timezone_id=Asia/Shanghai;timezone=GMT+08:00;is_daylight=0;dst_offset=0;channel=MI_APP_STORE;countryCode=CN;PassportDeviceId={Field("deviceId")};locale=zh_CN");
                request.Headers.TryAddWithoutValidation("miot-accept-encoding", "GZIP");
                request.Headers.TryAddWithoutValidation("miot-encrypt-algorithm", "ENCRYPT-RC4");
                request.Headers.TryAddWithoutValidation("x-xiaomi-protocal-flag-cli", "PROTOCAL-HTTP2");
                using var response = await _cloud.SendAsync(request, token);
                if (response.StatusCode is HttpStatusCode.Unauthorized or HttpStatusCode.Forbidden)
                {
                    if (attempt == 0 && await RefreshAccountAsync(token)) continue;
                    throw new MijiaLoginRequiredException();
                }
                response.EnsureSuccessStatusCode();
                string body = await response.Content.ReadAsStringAsync(token);
                JsonDocument document;
                try { document = JsonDocument.Parse(body); }
                catch (JsonException) { document = JsonDocument.Parse(MijiaProtocol.Decode(body, secret, nonce)); }
                using (document)
                {
                    var root = document.RootElement;
                    int code = root.TryGetProperty("code", out var c) ? c.GetInt32() : 0;
                    if (code == 0 && root.TryGetProperty("result", out var result)) return result.Clone();
                    if (code is -10000 or -3 or 401 or -10001)
                    {
                        if (attempt == 0 && await RefreshAccountAsync(token)) continue;
                        throw new MijiaLoginRequiredException();
                    }
                    throw new InvalidOperationException($"米家请求未完成（{code}），请稍后刷新。");
                }
            }
            throw new MijiaLoginRequiredException();
        }
        finally { _gate.Release(); }
    }

    private async Task<JsonObject> ServiceLoginAsync(CancellationToken token)
    {
        using var request = new HttpRequestMessage(HttpMethod.Get, "https://account.xiaomi.com/pass/serviceLogin?_json=true&sid=mijia&_locale=zh_CN");
        request.Headers.TryAddWithoutValidation("User-Agent", Field("ua"));
        request.Headers.TryAddWithoutValidation("Cookie", $"deviceId={Field("deviceId")};pass_o={Field("pass_o")};passToken={Field("passToken")};userId={Field("userId")};cUserId={Field("cUserId")};uLocale=zh_CN");
        using var response = await _login.SendAsync(request, token);
        response.EnsureSuccessStatusCode();
        return ParseLogin(await response.Content.ReadAsStringAsync(token));
    }
    private async Task<bool> RefreshAccountAsync(CancellationToken token)
    {
        var data = await ServiceLoginAsync(token);
        if (data["code"]?.GetValue<int>() != 0 || data["location"] is null) return false;
        await CompleteCallbackAsync(data["location"]!.ToString(), token);
        Account["ssecurity"] = data["ssecurity"]?.DeepClone();
        LightingAccountStore.Save(Account);
        return true;
    }
    public async Task<MijiaQr> BeginLoginAsync(CancellationToken token)
    {
        LoadAccount();
        _account = new JsonObject
        {
            ["deviceId"] = Guid.NewGuid().ToString("N")[..16], ["pass_o"] = Guid.NewGuid().ToString("N")[..16],
            ["ua"] = "Android-15-11.0.701-Xiaomi-23046RP50C-OS2.0.212.0.VMYCNXM-" + Guid.NewGuid().ToString("N").ToUpperInvariant() + "-CN-SmartHome-MI_APP_STORE-64"
        };
        var service = await ServiceLoginAsync(token);
        var location = TrustedLoginUri(service["location"]?.ToString() ?? "");
        var query = new Dictionary<string, string>();
        foreach (string part in location.Query.TrimStart('?').Split('&', StringSplitOptions.RemoveEmptyEntries))
        {
            string[] pair = part.Split('=', 2);
            query[WebUtility.UrlDecode(pair[0])] = pair.Length == 2 ? WebUtility.UrlDecode(pair[1]) : "";
        }
        query["theme"] = ""; query["bizDeviceType"] = ""; query["_hasLogo"] = "false"; query["_qrsize"] = "240";
        query["_dc"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds().ToString();
        using var form = new FormUrlEncodedContent(query);
        string url = "https://account.xiaomi.com/longPolling/loginUrl?" + await form.ReadAsStringAsync(token);
        using var response = await _login.GetAsync(url, token);
        response.EnsureSuccessStatusCode();
        var qr = ParseLogin(await response.Content.ReadAsStringAsync(token));
        if (qr["code"]?.GetValue<int>() is int code && code != 0) throw new InvalidOperationException("暂时无法获取二维码，请稍后再试。");
        byte[] image = await _public.GetByteArrayAsync(TrustedLoginUri(qr["qr"]?.ToString() ?? ""), token);
        return new(image, TrustedLoginUri(qr["lp"]?.ToString() ?? "").AbsoluteUri);
    }
    public async Task CompleteLoginAsync(MijiaQr qr, CancellationToken token)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
        timeout.CancelAfter(TimeSpan.FromSeconds(125));
        using var response = await _login.GetAsync(TrustedLoginUri(qr.PollUrl), timeout.Token);
        response.EnsureSuccessStatusCode();
        var data = ParseLogin(await response.Content.ReadAsStringAsync(timeout.Token));
        if (data["code"]?.GetValue<int>() is int code && code != 0) throw new InvalidOperationException("二维码已过期，请重新获取。");
        foreach (string key in new[] { "psecurity", "nonce", "ssecurity", "passToken", "userId", "cUserId" }) Account[key] = data[key]?.DeepClone();
        await CompleteCallbackAsync(data["location"]?.ToString() ?? "", timeout.Token);
        if (!HasAccount) throw new MijiaLoginRequiredException();
        LightingAccountStore.Save(Account);
    }
    private async Task CompleteCallbackAsync(string url, CancellationToken token)
    {
        using var response = await _login.GetAsync(TrustedLoginUri(url), token);
        response.EnsureSuccessStatusCode();
        foreach (Cookie cookie in _cookies.GetAllCookies())
            if (cookie.Name is "serviceToken" or "cUserId" or "userId" or "passToken") Account[cookie.Name] = cookie.Value;
    }
    private static Uri TrustedLoginUri(string value)
    {
        if (!Uri.TryCreate(value, UriKind.Absolute, out var uri) || uri.Scheme != "https" ||
            !(uri.Host.EndsWith(".xiaomi.com", StringComparison.OrdinalIgnoreCase) || uri.Host.EndsWith(".mi.com", StringComparison.OrdinalIgnoreCase) || uri.Host.EndsWith(".mijia.tech", StringComparison.OrdinalIgnoreCase)))
            throw new InvalidOperationException("小米登录服务返回了无效地址，请稍后重试。");
        return uri;
    }
    private static JsonObject ParseLogin(string text) => JsonNode.Parse(text.Replace("&&&START&&&", "", StringComparison.Ordinal)) as JsonObject ?? throw new InvalidOperationException("登录服务返回了无效结果。");
    private static string Text(JsonElement value, string key) => value.TryGetProperty(key, out var text) ? text.ToString() : "";
    private static string SceneName(string name) => name switch
    {
        "None" => "自定义", "Lighting" => "明亮", "Leisure" => "休闲", "Warmth" => "温馨", "Sunset" => "落日", "Sky" => "晴空", "Peach" => "蜜桃", "Lavender" => "薰衣草",
        "Blues" => "蓝调", "Forest" => "森林", "Beach" => "海滩", "Snow Mountain" => "雪山", "Fireside" => "炉火", "Dawn" => "晨曦", "Meditation" => "冥想", "Aurora" => "极光",
        "Wave" => "海浪", "Illusion" => "幻境", "Sakura" => "樱花", "Firefly" => "萤火", "Moon Halo" => "月晕", "Autumn Leaves" => "秋叶", "Night Light" => "夜灯", "Sleep Aid" => "助眠", "Wake Up" => "唤醒", _ => name
    };
    public void Dispose() { _lan.Dispose(); _cloud.Dispose(); _public.Dispose(); _login.Dispose(); }
}
