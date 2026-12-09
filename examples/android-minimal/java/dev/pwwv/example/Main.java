package dev.pwwv.example;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.view.ViewGroup;
import android.webkit.WebView;
import android.widget.FrameLayout;
import dev.pwwv.Pwwv;

/**
 * One WebView. Started with the extra {@code pwwv=true}, it serves the playwright-webview test server
 * (port from the extra {@code pwwv_port}, 0 picks one) and lets {@code context.newPage()} stack new
 * WebViews on top.
 */
public class Main extends Activity {
    static final String PAGE =
        "<!doctype html><title>android-minimal</title><h1>android-minimal</h1><button onclick=\"this.textContent='clicked'\">go</button>";

    private FrameLayout root;

    private WebView webView() {
        WebView web = new WebView(this);
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setDomStorageEnabled(true);
        root.addView(web, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        return web;
    }

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        root = new FrameLayout(this);
        setContentView(root);
        WebView web = webView();
        if (getIntent().getBooleanExtra("pwwv", false)) {
            System.loadLibrary("pwwv_example");
            Pwwv.setPageFactory(() -> {
                WebView v = webView();
                v.loadUrl("about:blank");
                return v;
            });
            Pwwv.serve(web, getIntent().getIntExtra("pwwv_port", 0), (id, error) -> Log.i("pwwv", error == null ? "page " + id : "attach failed: " + error));
        }
        web.loadDataWithBaseURL(null, PAGE, "text/html", "utf-8", null);
    }
}
