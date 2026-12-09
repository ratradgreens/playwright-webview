package dev.pwwv;

import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.ConsoleMessage;
import android.webkit.JsPromptResult;
import android.webkit.JsResult;
import android.webkit.PermissionRequest;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebView;
import java.security.SecureRandom;
import java.util.HashMap;
import java.util.Map;
import java.util.WeakHashMap;
import org.json.JSONObject;

/**
 * Makes Android WebViews pages of the playwright-webview agent in the app's Rust library.
 *
 * <pre>
 * // Rust, once: let agent = Agent::new(); agent.attach_android(); then agent.connect(...)
 * System.loadLibrary("myapp");   // the Rust library linking playwright-webview with features "embedded" and "android"
 * Pwwv.attach(webView, (pageId, error) -&gt; { ... });   // on the main thread, after the app set its own clients
 * Pwwv.detach(webView);                               // before webView.destroy()
 * Pwwv.setPageFactory(() -&gt; { WebView v = ...; layout.addView(v); v.loadUrl("about:blank"); return v; });
 * </pre>
 *
 * Attaching turns on WebView debugging for the app ({@link WebView#setWebContentsDebuggingEnabled}): the
 * agent drives pages through the WebView's DevTools socket, which only the app itself and adb can reach.
 * It also replaces the WebView's {@link WebChromeClient} with one that hands JavaScript dialogs to the
 * agent and passes the rest to the client the app had set (Android 8 and later).
 *
 * <p>The agent calls this class's package-private methods from Rust, by name: an app that shrinks its code
 * (R8, ProGuard) keeps them with {@code -keep class dev.pwwv.Pwwv { *; }}.
 *
 * <p>For tests, {@link #serve} attaches to the agent's loopback test server instead (Rust feature
 * {@code automation}); its endpoint ({@code PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN}) is
 * written to logcat with tag {@code pwwv}; reach it from the host with {@code adb forward tcp:PORT tcp:PORT}.
 */
public final class Pwwv {
    /** How attaching went: {@code error} is null and {@code pageId} the page's id, or the reason it failed. */
    public interface Listener {
        void onPage(long pageId, String error);

        /** {@code page.close()} asked to close this WebView. By default it is removed from its parent and destroyed. */
        default void onClose(WebView webView) {
            detach(webView);
            if (webView.getParent() instanceof ViewGroup) ((ViewGroup) webView.getParent()).removeView(webView);
            webView.destroy();
        }
    }

    /** Makes a WebView for {@code context.newPage()}, on the main thread: added to a layout and loading a document. */
    public interface PageFactory {
        WebView create();
    }

    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final SecureRandom RANDOM = new SecureRandom();
    private static final Map<String, Entry> BY_TAG = new HashMap<>();
    private static final Map<WebView, String> TAGS = new WeakHashMap<>();
    private static PageFactory factory;

    private static final class Entry {
        final WebView view;
        final Listener listener;
        JsResult dialog;
        String dialogDefault = "";

        Entry(WebView view, Listener listener) {
            this.view = view;
            this.listener = listener;
        }
    }

    private Pwwv() {}

    /** Makes {@code webView} a page of the app's agent. Call on the main thread; the listener runs there too. */
    public static void attach(WebView webView, Listener listener) {
        attach(webView, listener, -1);
    }

    /** Makes {@code webView} a page of the agent's test server, listening on {@code port} (0 picks one). */
    public static void serve(WebView webView, int port, Listener listener) {
        attach(webView, listener, Math.max(port, 0));
    }

    /** Sets what {@code context.newPage()} creates. */
    public static void setPageFactory(PageFactory f) {
        factory = f;
        // The agent calls back into this class from its own threads: it needs the class before the first
        // attach, as context.newPage() can come first.
        nativeInit();
    }

    /** The WebView is about to be destroyed: its page closes. Call on the main thread. */
    public static void detach(WebView webView) {
        String tag = TAGS.remove(webView);
        if (tag == null) return;
        Entry e = BY_TAG.remove(tag);
        if (e != null && e.dialog != null) e.dialog.cancel();
        nativeDetach(tag);
    }

    private static void attach(WebView webView, Listener listener, int port) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            MAIN.post(() -> attach(webView, listener, port));
            return;
        }
        if (TAGS.containsKey(webView)) {
            listener.onPage(-1, "this WebView is already attached");
            return;
        }
        WebView.setWebContentsDebuggingEnabled(true);
        byte[] b = new byte[12];
        RANDOM.nextBytes(b);
        StringBuilder tag = new StringBuilder("pwwv-");
        for (byte x : b) tag.append(String.format("%02x", x));
        String t = tag.toString();
        Entry e = new Entry(webView, listener);
        BY_TAG.put(t, e);
        TAGS.put(webView, t);
        WebChromeClient previous = Build.VERSION.SDK_INT >= 26 ? webView.getWebChromeClient() : null;
        webView.setWebChromeClient(new Chrome(t, previous));
        // After layout, so the size is known; the tag is set first so the agent can find this WebView's target.
        webView.post(() -> tag(webView, t, () -> {
            float d = webView.getResources().getDisplayMetrics().density;
            nativeAttach(t, Math.round(webView.getWidth() / d), Math.round(webView.getHeight() / d), port);
        }));
    }

    private static void tag(WebView v, String tag, Runnable then) {
        v.evaluateJavascript("globalThis.__pwwvTag=" + JSONObject.quote(tag) + ";0", r -> {
            if (then != null) then.run();
        });
    }

    // Called by the agent, on any thread.

    static void retag(String tag) {
        MAIN.post(() -> {
            Entry e = BY_TAG.get(tag);
            if (e != null) tag(e.view, tag, null);
        });
    }

    static void attached(String tag, long pageId, String error) {
        MAIN.post(() -> {
            Entry e = BY_TAG.get(tag);
            if (e == null) return;
            if (error != null) {
                BY_TAG.remove(tag);
                TAGS.remove(e.view);
            }
            e.listener.onPage(pageId, error);
        });
    }

    static void answer(String tag, boolean accept, String text) {
        MAIN.post(() -> {
            Entry e = BY_TAG.get(tag);
            if (e == null || e.dialog == null) return;
            JsResult r = e.dialog;
            e.dialog = null;
            if (!accept) r.cancel();
            else if (r instanceof JsPromptResult) ((JsPromptResult) r).confirm(text != null ? text : e.dialogDefault);
            else r.confirm();
        });
    }

    static void close(String tag) {
        MAIN.post(() -> {
            Entry e = BY_TAG.get(tag);
            if (e != null) e.listener.onClose(e.view);
        });
    }

    static boolean newPage(long request, int port) {
        PageFactory f = factory;
        if (f == null) return false;
        MAIN.post(() -> {
            WebView v;
            try {
                v = f.create();
            } catch (RuntimeException ex) {
                nativeNewPage(request, -1, String.valueOf(ex));
                return;
            }
            attach(v, (id, error) -> nativeNewPage(request, id, error), port);
        });
        return true;
    }

    /** Hands JavaScript dialogs to the agent; everything else goes to the app's own client. */
    private static final class Chrome extends WebChromeClient {
        private final String tag;
        private final WebChromeClient app;

        Chrome(String tag, WebChromeClient app) {
            this.tag = tag;
            this.app = app;
        }

        private boolean hold(JsResult r, String kind, String message, String def) {
            Entry e = BY_TAG.get(tag);
            if (e == null) return false;
            if (e.dialog != null) e.dialog.cancel();
            e.dialog = r;
            e.dialogDefault = def;
            nativeDialog(tag, kind, message == null ? "" : message, def);
            return true;
        }

        @Override public boolean onJsAlert(WebView v, String url, String message, JsResult r) {
            return hold(r, "alert", message, "") || (app != null && app.onJsAlert(v, url, message, r));
        }

        @Override public boolean onJsConfirm(WebView v, String url, String message, JsResult r) {
            return hold(r, "confirm", message, "") || (app != null && app.onJsConfirm(v, url, message, r));
        }

        @Override public boolean onJsPrompt(WebView v, String url, String message, String def, JsPromptResult r) {
            return hold(r, "prompt", message, def == null ? "" : def) || (app != null && app.onJsPrompt(v, url, message, def, r));
        }

        @Override public boolean onJsBeforeUnload(WebView v, String url, String message, JsResult r) {
            return hold(r, "beforeunload", message, "") || (app != null && app.onJsBeforeUnload(v, url, message, r));
        }

        @Override public void onProgressChanged(WebView v, int progress) {
            if (app != null) app.onProgressChanged(v, progress);
        }

        @Override public void onReceivedTitle(WebView v, String title) {
            if (app != null) app.onReceivedTitle(v, title);
        }

        @Override public boolean onConsoleMessage(ConsoleMessage m) {
            return app != null ? app.onConsoleMessage(m) : super.onConsoleMessage(m);
        }

        @Override public void onPermissionRequest(PermissionRequest request) {
            if (app != null) app.onPermissionRequest(request);
            else super.onPermissionRequest(request);
        }

        @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> callback, FileChooserParams params) {
            return app != null ? app.onShowFileChooser(v, callback, params) : super.onShowFileChooser(v, callback, params);
        }

        @Override public boolean onCreateWindow(WebView v, boolean dialog, boolean userGesture, Message resultMsg) {
            return app != null && app.onCreateWindow(v, dialog, userGesture, resultMsg);
        }

        @Override public void onCloseWindow(WebView v) {
            if (app != null) app.onCloseWindow(v);
        }

        @Override public void onShowCustomView(View view, CustomViewCallback callback) {
            if (app != null) app.onShowCustomView(view, callback);
            else super.onShowCustomView(view, callback);
        }

        @Override public void onHideCustomView() {
            if (app != null) app.onHideCustomView();
            else super.onHideCustomView();
        }
    }

    private static native void nativeInit();
    private static native void nativeAttach(String tag, int width, int height, int port);
    private static native void nativeDetach(String tag);
    private static native void nativeDialog(String tag, String kind, String message, String defaultValue);
    private static native void nativeNewPage(long request, long pageId, String error);
}
