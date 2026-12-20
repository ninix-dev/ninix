// Adapted from Starward 0.19.6, Copyright (c) 2023 Scighost, MIT (LICENSE-Starward).
// The layout, title bar, WebView2 events and share controls follow the upstream window.
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.Web.WebView2.Core;
using Starward.Language;
using System;
using System.Collections.Generic;
using System.IO;
using System.Net.Http;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using System.Threading;
using System.Threading.Tasks;
using Windows.Graphics;
using Windows.Storage;
using Windows.System;

namespace Starward.Features.GameRecord;

public sealed partial class BBSWebBridgeWindow : WindowBase
{

    private static readonly HttpClient _httpClient = new(new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false });
    private readonly RecordLink link;
    private const string miHoYoJSInterface = """
        if (window === top && window.MiHoYoJSInterface === undefined) {
            window.MiHoYoJSInterface = {
                postMessage: function(arg) { chrome.webview.postMessage(typeof arg === "string" ? arg : JSON.stringify(arg)) },
                closePage: function() { this.postMessage('{"method":"closePage"}') },
            };
        }
        """;

    private const string HideScrollBarScript = """
        let st = document.createElement('style');
        st.innerHTML = '::-webkit-scrollbar{display:none}';
        document.querySelector('body').appendChild(st);
        """;

    internal BBSWebBridgeWindow(RecordLink connection)
    {
        link = connection;
        this.InitializeComponent();
        InitializeWindow();
        this.Closed += BBSWebBridgeWindow_Closed;
    }

    private void InitializeWindow()
    {
        AppWindow.TitleBar.ExtendsContentIntoTitleBar = true;
        Title = Lang.HoyolabToolboxPage_BattleChronicle;
        RootGrid.RequestedTheme = ShouldAppsUseDarkMode() ? ElementTheme.Dark : ElementTheme.Light;
        AdaptTitleBarButtonColorToActuallTheme();
        SetIcon();
        CenterInScreen();
    }

    private void CenterInScreen()
    {
        Microsoft.UI.WindowId windowId = MainWindowId.Value == 0 ? AppWindow.Id : MainWindowId;
        RectInt32 workArea = DisplayArea.GetFromWindowId(windowId, DisplayAreaFallback.Nearest).WorkArea;
        int h = (int)(workArea.Height * 0.95);
        int w = (int)(h / 16.0 * 9.0);
        if (w > workArea.Width)
        {
            w = (int)(workArea.Width * 0.95);
            h = (int)(w * 16.0 / 9.0);
        }
        int x = workArea.X + (workArea.Width - w) / 2;
        int y = workArea.Y + (workArea.Height - h) / 2;
        AppWindow.MoveAndResize(new RectInt32(x, y, w, h));
    }

    public event EventHandler<object>? WebPageClosed;

    internal void ActivateRole(Dictionary<string, object> user)
    {
        if (AppWindow is null) return;
        link.Initial.Replies["getUserInfo"] = new JsResult { Data = user };
        // 首次导航前直接使用最新角色，完成后再切换则复用原 WebView2。
        if (navigated) _ = LoadPageAsync(true);
        Activate();
    }

    private bool closed;
    private bool navigated;
    private bool initialized;
    private async Task InitializeWebViewAsync()
    {
        if (initialized)
        {
            return;
        }
        const int ERROR_BUSY = unchecked((int)0x800700AA);
        const int ERROR_INVALID_STATE = unchecked((int)0x8007139F);
        for (int attempt = 0; ; attempt++)
        {
            try
            {
                var env = await CoreWebView2Environment.CreateAsync();
                var options = env.CreateCoreWebView2ControllerOptions();
                options.ProfileName = link.Initial.Profile;
                await webview2.EnsureCoreWebView2Async(env, options);
                break;
            }
            catch (Exception ex) when (attempt < 3 && ex.HResult is ERROR_BUSY or ERROR_INVALID_STATE)
            {
                // Another process sharing this user data folder may be
                // shutting down its last WebView.
                await Task.Delay(300 * (attempt + 1));
            }
        }
        var coreWebView2 = webview2.CoreWebView2;
        coreWebView2.Settings.UserAgent = link.Initial.Agent;
        link.Configure(coreWebView2);
        await coreWebView2.AddScriptToExecuteOnDocumentCreatedAsync(miHoYoJSInterface);

        coreWebView2.NavigationStarting -= Corewebview2_NavigationStarting;
        coreWebView2.NavigationStarting += Corewebview2_NavigationStarting;
        coreWebView2.NavigationCompleted += Corewebview2_NavigationCompleted;
        coreWebView2.DOMContentLoaded -= Corewebview2_DOMContentLoaded;
        coreWebView2.DOMContentLoaded += Corewebview2_DOMContentLoaded;
        coreWebView2.WebMessageReceived -= CoreWebView2_WebMessageReceived;
        coreWebView2.WebMessageReceived += CoreWebView2_WebMessageReceived;
        coreWebView2.DocumentTitleChanged -= CoreWebView2_DocumentTitleChanged;
        coreWebView2.DocumentTitleChanged += CoreWebView2_DocumentTitleChanged;

        initialized = true;
    }

    public async Task LoadPageAsync(bool force = false)
    {
        try
        {
            var start = await link.Ready;
            if (closed) return;
            var uri = new Uri(start.Url);
            await InitializeWebViewAsync();
            if (closed) return;

            var coreWebView2 = webview2.CoreWebView2;
            if (force && navigated)
            {
                coreWebView2.Navigate(uri.AbsoluteUri);
                return;
            }
            if (!navigated)
            {
                var manager = coreWebView2.CookieManager;
                // 先确认此账号和游戏的旧 Cookie 已清理，再安装当前授权。
                manager.DeleteAllCookies();
                await manager.GetCookiesAsync(string.Empty);
                if (closed) return;
                link.SetCookies(manager);
                coreWebView2.Navigate(uri.AbsoluteUri);
                navigated = true;
            }
        }
        catch (OperationCanceledException) when (link.Ready.IsCanceled)
        {
            // 预热到期或打开中途取消。管道监听器负责关窗。
        }
        catch
        {
            if (!closed && AppWindow is not null)
            {
                Environment.ExitCode = 3;
                Close();
            }
        }
    }
    #region Core WebView

    private void Corewebview2_NavigationStarting(Microsoft.Web.WebView2.Core.CoreWebView2 sender, Microsoft.Web.WebView2.Core.CoreWebView2NavigationStartingEventArgs args)
    {
        if (!link.Allowed(args.Uri)) args.Cancel = true;
    }

    private void Corewebview2_NavigationCompleted(CoreWebView2 sender, CoreWebView2NavigationCompletedEventArgs args)
    {
        Loading.Visibility = Visibility.Collapsed;
    }

    private async void Corewebview2_DOMContentLoaded(Microsoft.Web.WebView2.Core.CoreWebView2 sender, Microsoft.Web.WebView2.Core.CoreWebView2DOMContentLoadedEventArgs args)
    {
        try
        {
            await webview2.ExecuteScriptAsync(HideScrollBarScript);
        }
        catch { }
    }

    private async void CoreWebView2_WebMessageReceived(Microsoft.Web.WebView2.Core.CoreWebView2 sender, Microsoft.Web.WebView2.Core.CoreWebView2WebMessageReceivedEventArgs args)
    {
        try
        {
            if (!link.Allowed(args.Source) || !link.Allowed(sender.Source)) return;
            string message = args.TryGetWebMessageAsString();
            if (message.Length > 65536) return;
            JsParam param = JsonSerializer.Deserialize<JsParam>(message)!;
            JsResult? result = await HandleJsMessageAsync(param);
            await CallbackAsync(param.Callback, result);
        }
        catch
        {
        }
    }

    private void CoreWebView2_DocumentTitleChanged(Microsoft.Web.WebView2.Core.CoreWebView2 sender, object args)
    {
        try
        {
            PageTitle.Text = Title = string.IsNullOrWhiteSpace(sender.DocumentTitle)
                ? Lang.HoyolabToolboxPage_BattleChronicle : sender.DocumentTitle;
        }
        catch { }
    }

    #endregion

    #region Js Message Method

    private async Task CallbackAsync(string? callback, JsResult? result)
    {
        if (callback is not { Length: <= 512 } || !link.Allowed(webview2.CoreWebView2.Source))
        {
            return;
        }
        var js = $"""
            javascript:mhyWebBridge({JsonSerializer.Serialize(callback)}{(result == null ? "" : "," + result.ToString())})
            """;

        await webview2.ExecuteScriptAsync(js);
    }

    private async Task<JsResult?> HandleJsMessageAsync(JsParam param)
    {
        return param.Method switch
        {
            "closePage" => ClosePage(param),
            "getDS" or "getDS2" => await link.SignAsync(param.Method, param.Payload),
            "configure_share" => null,
            "eventTrack" => null,
            "pushPage" => PushPage(param),
            "showLoading" => null,
            "share" => await HandleShareAsync(param),
            _ => link.Initial.Replies.TryGetValue(param.Method, out JsResult? reply) ? reply : null,
        };
    }

    private async Task<JsResult?> HandleShareAsync(JsParam param)
    {
        if (param.Payload?["type"]?.ToString() is "screenshot")
        {
            await CaptureScreenshotAsync();
        }
        else if (param.Payload?["type"]?.ToString() is "image")
        {
            string? base64 = param.Payload?["content"]?["image_base64"]?.ToString();
            await ConvertScreenshotFromBase64StringAsync(base64);
        }
        else if (param.Payload?["imageUrls"]?[0]?.ToString() is string { Length: > 0 } url)
        {
            await DownloadScreenshotAsync(url);
        }
        return null;
    }

    private byte[]? screenshotBytes;

    private async Task CaptureScreenshotAsync()
    {
        try
        {
            string data = await webview2.CoreWebView2.CallDevToolsProtocolMethodAsync("Page.captureScreenshot", """{"captureBeyondViewport": true}""");
            string? base64 = JsonNode.Parse(data)?["data"]?.ToString();
            await ConvertScreenshotFromBase64StringAsync(base64);
        }
        catch
        {
            Grid_Screenshot.Visibility = Visibility.Collapsed;
        }
    }

    private async Task ConvertScreenshotFromBase64StringAsync(string? base64)
    {
        try
        {
            if (!string.IsNullOrWhiteSpace(base64))
            {
                screenshotBytes = Convert.FromBase64String(base64);
                var bitmap = new BitmapImage();
                await bitmap.SetSourceAsync(new MemoryStream(screenshotBytes).AsRandomAccessStream());
                Image_Screenshot.Source = bitmap;
                Grid_Screenshot.Visibility = Visibility.Visible;
            }
        }
        catch
        {
            Grid_Screenshot.Visibility = Visibility.Collapsed;
        }
    }

    private async Task DownloadScreenshotAsync(string url)
    {
        try
        {
            var source = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            if (!Uri.TryCreate(url, UriKind.Absolute, out var image) || image.Scheme != "https" || !image.IsDefaultPort || !image.Host.EndsWith(".mihoyo.com", StringComparison.OrdinalIgnoreCase)) return;
            screenshotBytes = await _httpClient.GetByteArrayAsync(image, source.Token);
            var bitmap = new BitmapImage();
            await bitmap.SetSourceAsync(new MemoryStream(screenshotBytes).AsRandomAccessStream());
            Image_Screenshot.Source = bitmap;
            Grid_Screenshot.Visibility = Visibility.Visible;
        }
        catch
        {
            Grid_Screenshot.Visibility = Visibility.Collapsed;
        }
    }

    private async void Button_SaveScreenshot_Click(object sender, RoutedEventArgs e)
    {
        await SaveScreenshotAsync();
    }

    private async Task SaveScreenshotAsync()
    {
        try
        {
            if (screenshotBytes is not null)
            {
                string name = $"{DateTimeOffset.Now.ToUnixTimeMilliseconds()}.png";
                string? file = await SaveLocation(name);
                if (!string.IsNullOrWhiteSpace(file))
                {
                    await File.WriteAllBytesAsync(file, screenshotBytes);
                    CloseScreenshotGrid();
                    var storage = await StorageFile.GetFileFromPathAsync(file);
                    var options = new FolderLauncherOptions();
                    options.ItemsToSelect.Add(storage);
                    await Launcher.LaunchFolderAsync(await storage.GetParentAsync(), options);
                }
            }
        }
        catch
        {
        }
    }

    private async void Button_CopyScreenshot_Click(object sender, RoutedEventArgs e)
    {
        await CopyScreenshotAsync();
    }

    private async Task CopyScreenshotAsync()
    {
        try
        {
            if (screenshotBytes is not null)
            {
                var stream = new Windows.Storage.Streams.InMemoryRandomAccessStream();
                await stream.AsStreamForWrite().WriteAsync(screenshotBytes);
                stream.Seek(0);
                var data = new Windows.ApplicationModel.DataTransfer.DataPackage();
                data.SetBitmap(Windows.Storage.Streams.RandomAccessStreamReference.CreateFromStream(stream));
                Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(data);
                CloseScreenshotGrid();
            }
        }
        catch
        {
        }
    }

    private async Task<string?> SaveLocation(string name)
    {
        var picker = new Windows.Storage.Pickers.FileSavePicker { SuggestedFileName = name };
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WindowHandle);
        picker.FileTypeChoices.Add("PNG", new[] { ".png" });
        return (await picker.PickSaveFileAsync())?.Path;
    }

    private void Button_CloseScreenshot_Click(object sender, RoutedEventArgs e)
    {
        CloseScreenshotGrid();
    }

    private void CloseScreenshotGrid()
    {
        try
        {
            screenshotBytes = null;
            Grid_Screenshot.Visibility = Visibility.Collapsed;
        }
        catch { }
    }

    private JsResult? ClosePage(JsParam param)
    {
        if (webview2.CoreWebView2.CanGoBack)
        {
            webview2.CoreWebView2.GoBack();
        }
        else
        {
            WebPageClosed?.Invoke(this, EventArgs.Empty);
        }
        return null;
    }

    private JsResult? PushPage(JsParam param)
    {
        string? url = param.Payload?["page"]?.ToString();
        if (url != null && link.Allowed(url))
        {
            // 避免在浏览星穹铁道我的全部角色时，出现版本过低的错误
            url = url.Replace("rolePageAccessNotAllowed=&", "");
            webview2.CoreWebView2.Navigate(url);
        }
        return null;
    }

    #endregion
    #region WebView Message Object

    private class JsParam
    {
        /// <summary>
        /// 方法名称
        /// </summary>
        [JsonPropertyName("method")]
        public string Method { get; set; } = "";

        /// <summary>
        /// 数据 可以为空
        /// </summary>
        [JsonPropertyName("payload")]
        public JsonNode? Payload { get; set; }

        /// <summary>
        /// 回调的名称，调用 JavaScript:mhyWebBridge 时作为首个参数传入
        /// </summary>
        [JsonPropertyName("callback")]
        public string? Callback { get; set; }
    }

    internal class JsResult
    {
        /// <summary>
        /// 代码
        /// </summary>
        [JsonPropertyName("retcode")]
        public int Code { get; set; }

        /// <summary>
        /// 消息
        /// </summary>
        [JsonPropertyName("message")]
        public string Message { get; set; } = string.Empty;

        /// <summary>
        /// 数据
        /// </summary>
        [JsonPropertyName("data")]
        public Dictionary<string, object> Data { get; set; } = default!;

        public override string ToString()
        {
            return JsonSerializer.Serialize(this);
        }

    }

    #endregion

    private void RootGrid_Loaded(object sender, RoutedEventArgs e)
    {
        RootGrid.Loaded -= RootGrid_Loaded;
        _ = LoadPageAsync();
    }

    private void BBSWebBridgeWindow_Closed(object sender, WindowEventArgs args)
    {
        closed = true;
        try
        {
            this.Closed -= BBSWebBridgeWindow_Closed;
            Button_SaveScreenshot.Click -= Button_SaveScreenshot_Click;
            Button_CopyScreenshot.Click -= Button_CopyScreenshot_Click;
            Button_CloseScreenshot.Click -= Button_CloseScreenshot_Click;

            if (webview2.CoreWebView2 is { } coreWebView2)
            {
                coreWebView2.NavigationStarting -= Corewebview2_NavigationStarting;
                coreWebView2.NavigationCompleted -= Corewebview2_NavigationCompleted;
                coreWebView2.DOMContentLoaded -= Corewebview2_DOMContentLoaded;
                coreWebView2.WebMessageReceived -= CoreWebView2_WebMessageReceived;
                coreWebView2.DocumentTitleChanged -= CoreWebView2_DocumentTitleChanged;
                coreWebView2.CookieManager.DeleteAllCookies();
                webview2.Close();
            }
        }
        catch
        {
        }
    }

}
