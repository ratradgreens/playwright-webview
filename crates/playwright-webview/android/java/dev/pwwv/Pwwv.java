package dev.pwwv;

import android.app.Activity;
import android.os.Handler;
import android.os.Looper;
import android.webkit.JsPromptResult;
import android.webkit.JsResult;
import android.webkit.WebChromeClient;
import android.webkit.WebView;

/**
 * Attaches the playwright-webview agent (the app's Rust library) to a WebView. Debug builds only:
 * it turns on WebView debugging and replaces the WebView's WebChromeClient so the agent can answer
 * JavaScript dialogs.
 *
 * <pre>System.loadLibrary("myapp"); // the Rust library linking playwright-webview with feature "android"
 * Pwwv.attach(this, webView, 0);</pre>
 *
 * The endpoint ({@code PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN}) is written to logcat
 * with tag {@code pwwv}; reach it from the host with {@code adb forward tcp:PORT tcp:PORT}.
 */
public final class Pwwv {
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static Activity activity;
    private static JsResult pending;
    private static String pendingDefault = "";

    private Pwwv() {}

    /** Starts the agent once {@code webView} is laid out. {@code port} 0 picks a free port. */
    public static void attach(Activity a, WebView webView, int port) {
        activity = a;
        WebView.setWebContentsDebuggingEnabled(true);
        webView.setWebChromeClient(new WebChromeClient() {
            @Override public boolean onJsAlert(WebView v, String url, String message, JsResult r) {
                return hold(r, "alert", message, "");
            }
            @Override public boolean onJsConfirm(WebView v, String url, String message, JsResult r) {
                return hold(r, "confirm", message, "");
            }
            @Override public boolean onJsPrompt(WebView v, String url, String message, String def, JsPromptResult r) {
                return hold(r, "prompt", message, def == null ? "" : def);
            }
            @Override public boolean onJsBeforeUnload(WebView v, String url, String message, JsResult r) {
                return hold(r, "beforeunload", message, "");
            }
        });
        webView.post(() -> {
            float d = webView.getResources().getDisplayMetrics().density;
            nativeAttach(port, Math.round(webView.getWidth() / d), Math.round(webView.getHeight() / d));
        });
    }

    private static boolean hold(JsResult r, String kind, String message, String def) {
        if (pending != null) pending.cancel();
        pending = r;
        pendingDefault = def;
        nativeDialog(kind, message == null ? "" : message, def);
        return true;
    }

    /** Called by the agent: answers the open dialog. {@code text} null keeps a prompt's default. */
    static void answer(boolean accept, String text) {
        MAIN.post(() -> {
            JsResult r = pending;
            pending = null;
            if (r == null) return;
            if (!accept) r.cancel();
            else if (r instanceof JsPromptResult) ((JsPromptResult) r).confirm(text != null ? text : pendingDefault);
            else r.confirm();
        });
    }

    /** Called by the agent: closes the activity. */
    static void close() {
        MAIN.post(() -> { if (activity != null) activity.finish(); });
    }

    private static native void nativeAttach(int port, int width, int height);
    private static native void nativeDialog(String kind, String message, String defaultValue);
}
