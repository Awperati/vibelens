package io.github.awperati.vibelens;

import android.Manifest;
import android.app.Activity;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.webkit.JavascriptInterface;
import android.webkit.PermissionRequest;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

import org.json.JSONObject;

import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Shows one page that is part of this app, and passes its questions to the Rust part. */
public final class Main extends Activity {
    /** Never looked up: every request to it is answered from inside the app. */
    private static final String HOME = "https://vibelens.invalid/";
    private static final int CAMERA = 1;

    private final ExecutorService work = Executors.newFixedThreadPool(4);
    private WebView web;
    private PermissionRequest wantsCamera;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        Link.start(getApplicationContext(), getFilesDir().getPath());

        web = new WebView(this);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMediaPlaybackRequiresUserGesture(false);
        web.setWebViewClient(new OnlyThisPage());
        web.setWebChromeClient(new Camera());
        web.addJavascriptInterface(new Questions(), "Phone");

        FrameLayout frame = new FrameLayout(this);
        frame.addView(web);
        frame.setOnApplyWindowInsetsListener(Main::keepClear);
        setContentView(frame);
        colours();

        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(0, this::back);
        }
        web.loadUrl(HOME);
    }

    /** Keeps the page out from under the status bar, the camera hole and the keyboard. */
    private static WindowInsets keepClear(View frame, WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            Insets i = insets.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            frame.setPadding(i.left, i.top, i.right, i.bottom);
            return WindowInsets.CONSUMED;
        }
        frame.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
        return insets.consumeSystemWindowInsets();
    }

    private void colours() {
        boolean dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
        getWindow().getDecorView().setBackgroundColor(getColor(R.color.panel));
        web.setBackgroundColor(getColor(R.color.back));
        if (Build.VERSION.SDK_INT >= 30) {
            int both = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                    | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            getWindow().getInsetsController().setSystemBarsAppearance(dark ? 0 : both, both);
        }
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        colours();
    }

    private void back() {
        web.evaluateJavascript("window.back()", went -> {
            if (!"true".equals(went)) {
                moveTaskToBack(true);
            }
        });
    }

    /** Only phones older than Android 13 call this. */
    @Override
    public void onBackPressed() {
        back();
    }

    @Override
    protected void onPause() {
        web.onPause();
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        web.onResume();
    }

    @Override
    protected void onDestroy() {
        work.shutdown();
        web.destroy();
        super.onDestroy();
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] names, int[] results) {
        super.onRequestPermissionsResult(code, names, results);
        if (code == CAMERA && wantsCamera != null) {
            answerCamera(results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED);
        }
    }

    private void answerCamera(boolean yes) {
        if (yes) {
            wantsCamera.grant(new String[] {PermissionRequest.RESOURCE_VIDEO_CAPTURE});
        } else {
            wantsCamera.deny();
        }
        wantsCamera = null;
    }

    /** What the page can call. The page is the only thing this web view ever shows. */
    private final class Questions {
        @JavascriptInterface
        public void ask(int id, String question) {
            work.execute(() -> {
                String answer = Link.ask(question);
                String call = "window.answer(" + id + "," + JSONObject.quote(answer) + ")";
                runOnUiThread(() -> {
                    if (!isDestroyed()) {
                        web.evaluateJavascript(call, null);
                    }
                });
            });
        }

        @JavascriptInterface
        public String name() {
            String given = Settings.Global.getString(getContentResolver(), Settings.Global.DEVICE_NAME);
            return given != null ? given : Build.MODEL;
        }
    }

    private static final class OnlyThisPage extends WebViewClient {
        @Override
        public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
            boolean page = HOME.equals(request.getUrl().toString());
            byte[] body = page ? Link.page().getBytes(StandardCharsets.UTF_8) : new byte[0];
            return new WebResourceResponse("text/html", "utf-8", page ? 200 : 404, page ? "OK" : "Not found",
                    null, new ByteArrayInputStream(body));
        }

        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            return true;
        }
    }

    private final class Camera extends WebChromeClient {
        @Override
        public void onPermissionRequest(PermissionRequest request) {
            wantsCamera = request;
            if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                answerCamera(true);
            } else {
                requestPermissions(new String[] {Manifest.permission.CAMERA}, CAMERA);
            }
        }
    }
}
