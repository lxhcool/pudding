using System.Net.Http;

namespace Pudding;

internal static class NetEaseMediaHttp
{
    internal static readonly HttpClient Client = new(new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false })
    {
        Timeout = TimeSpan.FromSeconds(6),
        MaxResponseContentBufferSize = 384 * 1024
    };
}
