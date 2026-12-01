package dev.pwwv.example;

import android.app.Activity;
import android.os.Bundle;
import android.webkit.WebView;
import dev.pwwv.Pwwv;

/** One WebView. Started with the extra {@code pwwv=true}, it attaches the playwright-webview agent. */
public class Main extends Activity {
    static final String PAGE =
        "<!doctype html><title>android-minimal</title><h1>android-minimal</h1><button onclick=\"this.textContent='clicked'\">go</button>";

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        WebView web = new WebView(this);
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setDomStorageEnabled(true);
        setContentView(web);
        if (getIntent().getBooleanExtra("pwwv", false)) {
            System.loadLibrary("pwwv_example");
            Pwwv.attach(this, web, getIntent().getIntExtra("pwwv_port", 0));
        }
        web.loadDataWithBaseURL(null, PAGE, "text/html", "utf-8", null);
    }
}
