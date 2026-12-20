using Microsoft.Web.WebView2.Core;
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace Starward.Features.GameRecord;

// 与启动器之间只使用子进程继承的匿名管道。网页回调不提供登录令牌或启动凭据。
internal sealed class RecordLink
{
    internal sealed record Start(string Url, string Profile, string Agent,
        Dictionary<string, string> Cookies, Dictionary<string, BBSWebBridgeWindow.JsResult> Replies);
    private readonly StreamReader input = new(Console.OpenStandardInput(), Encoding.UTF8);
    private readonly StreamWriter output = new(Console.OpenStandardOutput(), new UTF8Encoding(false)) { AutoFlush = true };
    private readonly SemaphoreSlim serial = new(1);
    private TaskCompletionSource<string>? pending;
    private readonly TaskCompletionSource<Start> ready = new(TaskCreationOptions.RunContinuationsAsynchronously);
    internal Task<Start> Ready => ready.Task;
    internal Start Initial { get; private set; } = null!;
    private bool zenless;
    private bool genshin;
    private string Host => zenless ? "act.mihoyo.com" : "webstatic.mihoyo.com";
    private string PagePath => zenless ? "/app/mihoyo-zzz-game-record/" : "/app/community-game-records/";

    private void Initialize(Start start)
    {
        var game = start.Url switch
        {
            "https://webstatic.mihoyo.com/app/community-game-records/?game_id=2" => "Genshin",
            "https://webstatic.mihoyo.com/app/community-game-records/?game_id=6" => "StarRail",
            "https://act.mihoyo.com/app/mihoyo-zzz-game-record/m.html?game_id=8" => "Zenless",
            _ => throw new InvalidDataException()
        };
        if (!start.Profile.StartsWith($"Records-{game}-", StringComparison.Ordinal))
            throw new InvalidDataException();
        zenless = game == "Zenless";
        genshin = game == "Genshin";
        Initial = start;
        ready.SetResult(start);
    }

    internal bool Allowed(string value) =>
        Uri.TryCreate(value, UriKind.Absolute, out var uri) && uri.Scheme == "https" && uri.IsDefaultPort &&
        uri.UserInfo.Length == 0 && uri.Host == Host &&
        uri.AbsolutePath.StartsWith(PagePath, StringComparison.Ordinal);

    internal void Listen(BBSWebBridgeWindow window)
    {
        var dispatcher = window.DispatcherQueue;
        _ = Task.Run(() =>
        {
            try
            {
                // 预热阶段只持有隐藏的空窗口。确认打开后先显示，再等设备与账号信息。
                if (input.ReadLine() != "open") return;
                dispatcher.TryEnqueue(() => window.Activate());
                var config = input.ReadLine();
                if (config == "profile")
                {
                    output.WriteLine(JsonSerializer.Serialize(Core.DeviceFp.DeviceService.CreateProfile()));
                    config = input.ReadLine();
                }
                if (config is null) return;
                Initialize(JsonSerializer.Deserialize<Start>(config) ?? throw new InvalidDataException());
                while (input.ReadLine() is string line)
                {
                    if (line == "activate") dispatcher.TryEnqueue(() => { if (window.AppWindow is not null) window.Activate(); });
                    else if (line.StartsWith("role ", StringComparison.Ordinal))
                    {
                        var user = JsonSerializer.Deserialize<Dictionary<string, object>>(line.AsSpan(5));
                        if (user is not null) dispatcher.TryEnqueue(() => window.ActivateRole(user));
                    }
                    else Volatile.Read(ref pending)?.TrySetResult(line);
                }
            }
            catch (Exception ex) when (ex is IOException or JsonException or InvalidDataException)
            {
                Environment.ExitCode = 2;
            }
            finally
            {
                ready.TrySetCanceled();
                Volatile.Read(ref pending)?.TrySetCanceled();
                dispatcher.TryEnqueue(() => { if (window.AppWindow is not null) window.Close(); });
            }
        });
    }

    internal void Configure(CoreWebView2 core)
    {
        if (core.Profile.IsInPrivateModeEnabled || !string.Equals(core.Profile.ProfileName, Initial.Profile, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException();
        core.Settings.AreDevToolsEnabled = false;
        core.Settings.AreHostObjectsAllowed = false;
        core.Settings.IsGeneralAutofillEnabled = false;
        core.Settings.IsPasswordAutosaveEnabled = false;
        core.Settings.AreDefaultContextMenusEnabled = false;
        core.NewWindowRequested += (sender, args) =>
        {
            args.Handled = true;
            if (args.IsUserInitiated && Allowed(sender.Source) && args.OriginalSourceFrameInfo is { } frame &&
                Allowed(frame.Source) && Allowed(args.Uri)) sender.Navigate(args.Uri);
        };
    }

    internal void SetCookies(CoreWebView2CookieManager manager)
    {
        void Set(string key, string value, string host, string path, bool isPrivate = true)
        {
            var cookie = manager.CreateCookie(key, value, host, path);
            cookie.IsSecure = true;
            cookie.IsHttpOnly = isPrivate;
            manager.AddOrUpdateCookie(cookie);
        }
        foreach (var (name, value) in Initial.Cookies)
        {
            if (name == "ltuid_v2") Set(name, value, Host, PagePath, false);
            Set(name, value, "api-takumi-record.mihoyo.com", zenless ? "/event/game_record_zzz/" : "/game_record/");
            Set(name, value, "api-takumi.mihoyo.com", "/binding/api/getUserGameRolesByCookie");
            if (!genshin)
            {
                Set(name, value, "api-takumi.mihoyo.com", "/event/toolcomsrv/risk/createGeetest");
                Set(name, value, "api-takumi.mihoyo.com", "/event/toolcomsrv/risk/verifyGeetest");
            }
            if (zenless)
            {
                Set(name, value, "api-takumi-record.mihoyo.com", "/game_record/card/wapi/getGameRecordCard");
                Set(name, value, "api-takumi.mihoyo.com", "/event/nap_ledger/month_info");
                Set(name, value, "api-takumi.mihoyo.com", "/event/nap_ledger/month_detail");
            }
        }
        Initial.Cookies.Clear();
    }

    // 由网页按回调结果组装请求，不拦截或修改验证请求。
    internal async Task<BBSWebBridgeWindow.JsResult?> SignAsync(string method, System.Text.Json.Nodes.JsonNode? payload)
    {
        await serial.WaitAsync();
        try
        {
            var response = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
            Volatile.Write(ref pending, response);
            await output.WriteLineAsync(JsonSerializer.Serialize(new { method, payload }));
            return JsonSerializer.Deserialize<BBSWebBridgeWindow.JsResult>(await response.Task);
        }
        finally
        {
            Volatile.Write(ref pending, null);
            serial.Release();
        }
    }
}
