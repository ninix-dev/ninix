// HYP 桌面登录组件的宿主接口。登录和验证全部由通行证页面处理。
(() => {
    if (window !== top || location.origin !== 'https://hyp-api.mihoyo.com' ||
        location.pathname !== '/index.html') return;
    const send = message => window.chrome.webview.postMessage(message);
    // 通行证弹窗和启动器主界面位于不同容器。只显示登录弹窗，保留其内的官网验证流程。
    document.addEventListener('DOMContentLoaded', () => {
        const style = document.createElement('style');
        style.textContent = `
            #root { visibility: hidden !important; pointer-events: none !important; }
            html, body { background: #f0f2f5 !important; }
            #hyp-account-popup .el-overlay { background: transparent !important; }`;
        document.head.append(style);
    }, { once: true });
    document.addEventListener('click', event => {
        if (event.target.closest?.('#hyp-account-popup .el-dialog__headerbtn')) {
            send({ name: 'exitApp' });
        }
    }, true);
    window.HYPClient = {
        addEventListener() {},
        removeEventListener() {},
        invokeMethod(name, value) {
            if (name === 'sendBetaLoginCredential' && value?.cookie && value.aid && value.mid) {
                const { aid, mid, cookie } = value;
                send({ name, aid, mid, cookie });
            } else if (name === 'exitApp') {
                send({ name });
            }
        }
    };
    window.CefViewQuery = ({ request, onSuccess }) => {
        let response = {};
        try {
            if (JSON.parse(request).action === 'getSettings') response.language = 'zh-cn';
        } catch {}
        queueMicrotask(() => onSuccess?.(JSON.stringify(response)));
    };
})();
