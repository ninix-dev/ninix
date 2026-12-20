// 只转发顶层官网页面的调用。原生窗口负责处理并通过 mhyWebBridge 异步回复。
(() => {
    const allowed = () => location.origin === '__SITE__' && location.pathname.startsWith('__PATH__');
    if (window !== top || !allowed() || window.MiHoYoJSInterface !== undefined) return;
    window.MiHoYoJSInterface = {
        postMessage(arg) {
            if (!allowed()) return;
            const message = typeof arg === 'string' ? arg : JSON.stringify(arg);
            if (message) window.chrome.webview.postMessage(message);
        },
        closePage() {
            this.postMessage('{"method":"closePage"}');
        }
    };
    document.addEventListener('DOMContentLoaded', () => {
        const style = document.createElement('style');
        style.textContent = '::-webkit-scrollbar{display:none}';
        document.head?.append(style);
    }, {once: true});
})();
