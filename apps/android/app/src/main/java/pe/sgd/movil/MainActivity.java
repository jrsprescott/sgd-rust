package pe.sgd.movil;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.DownloadManager;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Typeface;
import android.net.Uri;
import android.net.http.SslError;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Message;
import android.os.SystemClock;
import android.provider.DocumentsContract;
import android.text.SpannableString;
import android.text.TextUtils;
import android.text.format.DateUtils;
import android.text.style.ForegroundColorSpan;
import android.text.style.RelativeSizeSpan;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.CookieManager;
import android.webkit.SslErrorHandler;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.ArrayAdapter;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.PopupMenu;
import android.widget.ProgressBar;
import android.widget.TextView;
import android.widget.Toast;
import java.io.File;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.Deque;
import java.util.List;

/** El SGD dentro de la aplicación, con TramiteDoc integrado. */
public final class MainActivity extends Activity {
    /** Color del punto de estado: sin conexión, conectado y con problemas. */
    private static final int OFF = 0xFFC9D0DB, ON = 0xFF2F7D32, FAILED = 0xFFB4232F;
    private static final int PICK_ATTACHMENT = 1, PICK_DOCUMENT = 2, ASK_FOLDER = 3;

    /** Lo que se espera a que conteste el SGD, en milisegundos. */
    private static final int PATIENCE = 30_000;

    /** Lo que dura una conexión que llegó a funcionar, en milisegundos. */
    private static final int STABLE = 10_000;

    private final Runnable late = this::giveUp;
    /** Página principal y, encima, las ventanas que abre el SGD. */
    private final Deque<WebView> pages = new ArrayDeque<>();
    private FrameLayout web;
    private LinearLayout bar, texts;
    private View dot;
    private TextView status;
    private ProgressBar progress;
    private ValueCallback<Uri[]> attachment;
    private File wanted;
    private AlertDialog question;
    private boolean isDesktop = true;
    /** Enlace con el que el SGD abrió TramiteDoc, para poder reconectarlo. */
    private String link, pending;
    /** Conexión vigente, o nulo. Las anteriores pueden avisar tarde de que terminaron. */
    private Connection connection;
    private boolean isVisible, isLost;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        isDesktop = getPreferences(MODE_PRIVATE).getBoolean("computadora", true);
        bar = Ui.bar(this);
        dot = new View(this);
        LinearLayout.LayoutParams small = new LinearLayout.LayoutParams(Ui.dp(this, 10), Ui.dp(this, 10));
        small.setMarginEnd(Ui.dp(this, 12));
        bar.addView(dot, small);
        texts = new LinearLayout(this);
        texts.setGravity(Gravity.CENTER_VERTICAL);
        TextView title = Ui.title(this, "");
        title.setTextSize(20);
        SpannableString brand = new SpannableString(getString(R.string.app));
        brand.setSpan(new ForegroundColorSpan(getColor(R.color.marca)), 0, 3, 0);
        brand.setSpan(new ForegroundColorSpan(getColor(R.color.verde)), 3, brand.length(), 0);
        title.setText(brand);
        status = Ui.title(this, "");
        status.setTypeface(Typeface.DEFAULT);
        status.setTextSize(13);
        status.setTextColor(getColor(R.color.apagado));
        status.setEllipsize(TextUtils.TruncateAt.END);
        texts.addView(title);
        texts.addView(status);
        bar.addView(texts, new LinearLayout.LayoutParams(0, -2, 1));
        View documents = Ui.icon(this, R.drawable.ic_carpeta, "Documentos");
        documents.setOnClickListener(v -> openFolder());
        bar.addView(documents);
        View menu = Ui.icon(this, R.drawable.ic_mas, "Más opciones");
        menu.setOnClickListener(this::menu);
        bar.addView(menu);
        progress = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        progress.setProgressTintList(getColorStateList(R.color.verde));
        progress.setVisibility(View.INVISIBLE);
        web = new FrameLayout(this);
        LinearLayout screen = Ui.screen(this);
        screen.addView(bar);
        screen.addView(Ui.line(this));
        screen.addView(progress, new LinearLayout.LayoutParams(-1, Ui.dp(this, 3)));
        screen.addView(web, new LinearLayout.LayoutParams(-1, 0, 1));
        arrange();
        say("", OFF);
        setContentView(screen);
        addPage();
        if (home() == null) chooseSite();
        else goHome();
        new Thread(() -> Documents.clean(getApplicationContext())).start();
    }

    /** De pie, el estado va debajo del nombre; en horizontal, al lado, para dejar alto a la página. */
    private void arrange() {
        boolean isWide = Ui.isWide(this);
        bar.setLayoutParams(Ui.barSize(this));
        texts.setOrientation(isWide ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
        status.setPadding(isWide ? Ui.dp(this, 12) : 0, 0, 0, 0);
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        arrange();
    }

    /** Estado de TramiteDoc: el texto y el color del punto. */
    private void say(String text, int color) {
        String site = home() == null ? "Elige a qué SGD ingresas" : name(home());
        status.setText(text.isEmpty() ? site : site + " · " + text);
        dot.setBackground(Ui.round(color, Ui.dp(this, 5)));
    }

    /** Página de ingreso elegida, o nulo la primera vez. La versión de pruebas puede abrir el SGD simulado. */
    private String home() {
        String test = getPackageName().endsWith(".pruebas") ? getIntent().getStringExtra("sgd") : null;
        if (test != null) return test;
        String site = getPreferences(MODE_PRIVATE).getString("sitio", null);
        return Arrays.asList(Core.sites().split("\n")).contains(site) ? site : null;
    }

    private void chooseSite() {
        String[] sites = Core.sites().split("\n");
        String[] names = Arrays.stream(sites).map(MainActivity::name).toArray(String[]::new);
        int current = Arrays.asList(sites).indexOf(home());
        new AlertDialog.Builder(this).setTitle("¿A qué SGD ingresas?")
                .setSingleChoiceItems(names, current, (dialog, i) -> {
                    dialog.dismiss();
                    if (i == current) return;
                    // La sesión de TramiteDoc es del sistema anterior.
                    Core.stop();
                    getPreferences(MODE_PRIVATE).edit().putString("sitio", sites[i]).apply();
                    goHome();
                })
                .setCancelable(current >= 0).show();
    }

    /** Nombre corto de un SGD, el primero de su dirección: {@code sgdgeresa}. */
    private static String name(String site) {
        return String.valueOf(Uri.parse(site).getHost()).split("\\.")[0];
    }

    private void goHome() {
        link = null;
        isLost = false;
        while (pages.size() > 1) closePage();
        WebView page = pages.peek();
        // No se deja a la vista la página anterior: podría ser el ingreso de otro SGD.
        page.setVisibility(View.INVISIBLE);
        say("Abriendo…", OFF);
        page.removeCallbacks(late);
        page.postDelayed(late, PATIENCE);
        page.loadUrl(home());
    }

    /** El servidor aceptó la conexión pero no contesta: el navegador esperaría varios minutos. */
    private void giveUp() {
        pages.peekLast().stopLoading();
        showProblem(pages.peekLast());
    }

    private void showProblem(WebView page) {
        String text = "<meta name=viewport content='width=device-width'><body style='font:16px sans-serif;color:#1B1F2A;padding:24px'>"
                + "<div style='border:1px solid #C9D0DB;border-radius:14px;padding:20px'>"
                + "<h3 style='font-family:serif;color:#1F2A44;margin-top:0'>No se pudo abrir " + name(home()) + "</h3><p>Revisa el Internet. Si otras páginas funcionan, ese "
                + "sistema puede estar fuera de servicio.</p><p>Para reintentar: menú ⋮ → Ir al inicio. Para usar otro: "
                + "menú ⋮ → Cambiar de SGD.</p>";
        page.loadDataWithBaseURL(null, text, "text/html", "utf-8", null);
    }

    private void menu(View anchor) {
        PopupMenu menu = new PopupMenu(this, anchor);
        menu.getMenu().add("Recargar").setOnMenuItemClickListener(i -> { pages.peek().reload(); return true; });
        menu.getMenu().add("Reconectar TramiteDoc").setOnMenuItemClickListener(i -> {
            if (link == null) toast("Primero ingresa al SGD: TramiteDoc se conecta solo.");
            else connect(link);
            return true;
        });
        menu.getMenu().add("Ir al inicio").setOnMenuItemClickListener(i -> {
            goHome();
            return true;
        });
        menu.getMenu().add("Cambiar de SGD").setOnMenuItemClickListener(i -> { chooseSite(); return true; });
        menu.getMenu().add("Vista de computadora").setCheckable(true).setChecked(isDesktop).setOnMenuItemClickListener(i -> {
            isDesktop = !isDesktop;
            getPreferences(MODE_PRIVATE).edit().putBoolean("computadora", isDesktop).apply();
            for (WebView page : pages) configure(page);
            pages.peek().reload();
            return true;
        });
        menu.show();
    }

    // Páginas

    private WebView addPage() {
        WebView page = new WebView(this);
        configure(page);
        page.setWebViewClient(new Client());
        page.setWebChromeClient(new Chrome());
        page.setDownloadListener((url, agent, disposition, type, size) -> download(url, agent, disposition, type));
        pages.push(page);
        web.addView(page, new FrameLayout.LayoutParams(-1, -1));
        return page;
    }

    private void closePage() {
        WebView page = pages.pop();
        web.removeView(page);
        page.removeCallbacks(late);
        page.destroy();
    }

    private void configure(WebView page) {
        WebSettings settings = page.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setSupportMultipleWindows(true);
        settings.setJavaScriptCanOpenWindowsAutomatically(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setBuiltInZoomControls(true);
        settings.setDisplayZoomControls(false);
        settings.setUseWideViewPort(true);
        settings.setLoadWithOverviewMode(true);
        String agent = WebSettings.getDefaultUserAgent(this);
        settings.setUserAgentString(!isDesktop ? agent.replace("; wv", "") : agent
                .replaceFirst("\\([^)]*\\)", "(Windows NT 10.0; Win64; x64)")
                .replace("Version/4.0 ", "").replace(" Mobile", ""));
    }

    private final class Client extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            Uri url = request.getUrl();
            String scheme = String.valueOf(url.getScheme()).toLowerCase();
            if (scheme.equals("tramitedoc")) {
                // La comprobación de requisitos es de un solo uso: no sirve para reconectar.
                if (url.toString().contains("accion=TraDoc")) link = url.toString();
                if (Build.VERSION.SDK_INT >= 33) requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
                if (!Documents.canShare(MainActivity.this)) {
                    // Se conecta al contestar: la carpeta depende de la respuesta.
                    pending = url.toString();
                    requestPermissions(new String[] {Manifest.permission.WRITE_EXTERNAL_STORAGE}, ASK_FOLDER);
                    return true;
                }
                connect(url.toString());
                return true;
            }
            boolean isWeb = scheme.equals("https") || scheme.equals("http");
            if (!request.isForMainFrame() && isWeb) return false;
            String host = home() == null ? null : Uri.parse(home()).getHost();
            if (isWeb && host != null && host.equalsIgnoreCase(url.getHost())) return false;
            // Otras páginas, correos y teléfonos no se abren dentro de la sesión del SGD.
            if (isWeb || scheme.equals("mailto") || scheme.equals("tel")) {
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, url));
                } catch (ActivityNotFoundException e) {
                    toast("No hay una aplicación para abrir ese enlace.");
                }
            }
            return true;
        }

        @Override
        public void onPageCommitVisible(WebView view, String url) {
            if (view != pages.peekLast() || view.getVisibility() == View.VISIBLE) return;
            view.removeCallbacks(late);
            // Atrás no debe volver a otro SGD.
            view.clearHistory();
            view.setVisibility(View.VISIBLE);
            if (connection == null) say("", OFF);
        }

        @Override
        public void onReceivedSslError(WebView view, SslErrorHandler handler, SslError error) {
            handler.cancel();
            alert("La conexión con el SGD no es segura, así que no se abrió. Revisa la fecha del celular o cambia de red.");
        }

        @Override
        public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
            if (!request.isForMainFrame()) return;
            showProblem(view);
        }
    }

    private final class Chrome extends WebChromeClient {
        @Override
        public void onProgressChanged(WebView view, int value) {
            if (view != pages.peek()) return;
            progress.setProgress(value);
            progress.setVisibility(value < 100 ? View.VISIBLE : View.INVISIBLE);
        }

        @Override
        public boolean onCreateWindow(WebView view, boolean isDialog, boolean isUserGesture, Message result) {
            ((WebView.WebViewTransport) result.obj).setWebView(addPage());
            result.sendToTarget();
            return true;
        }

        @Override
        public void onCloseWindow(WebView window) {
            if (pages.size() > 1 && pages.peek() == window) closePage();
        }

        @Override
        public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
            if (attachment != null) attachment.onReceiveValue(null);
            attachment = callback;
            Intent intent = new Intent(Intent.ACTION_GET_CONTENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
            if (!pick(intent, PICK_ATTACHMENT)) {
                attachment = null;
                return false;
            }
            return true;
        }
    }

    private void download(String url, String agent, String disposition, String type) {
        if (!URLUtil.isHttpsUrl(url)) {
            toast("Esa descarga no es compatible.");
            return;
        }
        String name = URLUtil.guessFileName(url, disposition, type);
        DownloadManager.Request request = new DownloadManager.Request(Uri.parse(url))
                .addRequestHeader("User-Agent", agent)
                .setMimeType(type)
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED);
        String cookies = CookieManager.getInstance().getCookie(url);
        if (cookies != null) request.addRequestHeader("Cookie", cookies);
        if (Build.VERSION.SDK_INT >= 29) request.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name);
        getSystemService(DownloadManager.class).enqueue(request);
        toast("Descargando " + name);
    }

    // TramiteDoc

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        if (code != ASK_FOLDER || pending == null) return;
        connect(pending);
        pending = null;
    }

    private void connect(String link) {
        isLost = false;
        Connection next = new Connection();
        String error = Core.start(link, Documents.root(this).getPath(), Documents.hidden(this).getPath(), Build.MODEL, next);
        if (error != null) {
            alert(error);
            return;
        }
        connection = next;
        startForegroundService(new Intent(this, SessionService.class));
    }

    private void openFolder() {
        List<File> files = Documents.drafts(this);
        if (files.isEmpty()) {
            alert("Aquí aparecerán los documentos que generes en el SGD.");
            return;
        }
        ListView list = new ListView(this);
        list.setDivider(null);
        AlertDialog dialog = new AlertDialog.Builder(this).setTitle("Mis documentos").setView(list)
                .setNegativeButton("Cerrar", null).create();
        list.setAdapter(new ArrayAdapter<>(this, 0, files) {
            @Override
            public View getView(int i, View old, ViewGroup parent) {
                return row(getItem(i));
            }
        });
        list.setOnItemClickListener((parent, view, i, id) -> {
            dialog.dismiss();
            actions(files.get(i));
        });
        dialog.show();
    }

    /** Fila de la lista: el tipo, el nombre y cuándo cambió. */
    private View row(File file) {
        boolean isPdf = Documents.isPdf(file);
        LinearLayout row = new LinearLayout(this);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(Ui.dp(this, 24), Ui.dp(this, 10), Ui.dp(this, 24), Ui.dp(this, 10));
        TextView badge = Ui.title(this, isPdf ? "PDF" : "W");
        badge.setTextColor(0xFFFFFFFF);
        badge.setTypeface(Typeface.DEFAULT_BOLD);
        badge.setTextSize(isPdf ? 12 : 17);
        badge.setGravity(Gravity.CENTER);
        badge.setBackground(Ui.round(isPdf ? 0xFFB4232F : 0xFF2B5AA5, Ui.dp(this, 10)));
        row.addView(badge, new LinearLayout.LayoutParams(Ui.dp(this, 40), Ui.dp(this, 40)));
        TextView text = new TextView(this);
        text.setPadding(Ui.dp(this, 14), 0, 0, 0);
        text.setTextColor(0xFF1B1F2A);
        text.setTextSize(15);
        SpannableString content = new SpannableString(file.getName() + "\n" + DateUtils.getRelativeTimeSpanString(file.lastModified()));
        int name = file.getName().length();
        content.setSpan(new ForegroundColorSpan(0xFF5A6478), name, content.length(), 0);
        content.setSpan(new RelativeSizeSpan(.85f), name, content.length(), 0);
        text.setText(content);
        row.addView(text, new LinearLayout.LayoutParams(0, -2, 1));
        return row;
    }

    private void actions(File file) {
        File pdf = new File(file.getPath().replaceFirst("\\.[^.]*$", ".pdf"));
        String[] options = {"Abrir", "Compartir", "Elegir su PDF", "Borrar del celular"};
        new AlertDialog.Builder(this).setTitle(file.getName()).setItems(options, (dialog, i) -> {
            if (i == 0) show(file);
            else if (i == 1) Documents.share(this, file);
            else if (i == 2) pickPdf(pdf);
            else new AlertDialog.Builder(this).setMessage("¿Borrar " + file.getName() + " de este celular? Lo que ya cargaste al SGD no se borra.")
                        .setPositiveButton("Borrar", (d, w) -> file.delete()).setNegativeButton("Cancelar", null).show();
        }).show();
    }

    private void show(File file) {
        if (Documents.isPdf(file)) {
            startActivity(new Intent(this, PdfActivity.class).putExtra(PdfActivity.PATH, file.getPath()));
        } else if (!Documents.openWith(this, file)) {
            alert("Para abrir " + file.getName() + " instala Word, Documentos de Google o WPS desde Play Store.");
        } else if (Documents.type(file).equals(Documents.DOCX)) {
            toast("Al terminar, exporta a PDF y compártelo con «Usar en el SGD».");
        }
    }

    private void askPdf(File file) {
        // El SGD puede preguntar dos veces: al verificar y al cargar.
        if (question != null && question.isShowing()) return;
        question = new AlertDialog.Builder(this)
                .setTitle("Falta el PDF")
                .setMessage("Para cargar " + file.getName() + ":\n\n1. En Word, exporta el documento a PDF, por ejemplo en Descargas/TDocumentos.\n"
                        + "2. Compártelo con «Usar en el SGD», o elígelo aquí.\n3. Vuelve a cargarlo en el SGD.")
                .setPositiveButton("Elegir PDF", (dialog, i) -> pickPdf(file))
                .setNegativeButton("Cerrar", null).show();
    }

    /** Lo que pide TramiteDoc mientras dura una conexión. */
    private final class Connection implements Core.Listener {
        private final long start = SystemClock.elapsedRealtime();

        @Override
        public void open(String path) {
            status("Conectado con el SGD.");
            runOnUiThread(() -> show(new File(path)));
        }

        @Override
        public void openFolder(String unused) {
            runOnUiThread(MainActivity.this::openFolder);
        }

        @Override
        public void missing(String path) {
            File file = new File(path);
            if (Documents.isPdf(file)) runOnUiThread(() -> askPdf(file));
        }

        @Override
        public void status(String text) {
            runOnUiThread(() -> {
                if (connection == this) say(text, ON);
            });
        }

        @Override
        public void finished(String error) {
            runOnUiThread(() -> {
                // Si ya hay otra conexión, el servicio que la mantiene debe seguir.
                if (connection != this) return;
                connection = null;
                // Sin enlace, solo fue la comprobación de requisitos.
                String ended = link == null ? "" : "TramiteDoc desconectado";
                say(error == null ? ended : error, error == null ? OFF : FAILED);
                stopService(new Intent(MainActivity.this, SessionService.class));
                isLost = error != null && link != null;
                // Si no duró nada, insistir enseguida no ayuda: se reintenta al volver a la aplicación.
                if (isLost && isVisible && SystemClock.elapsedRealtime() - start > STABLE) connect(link);
            });
        }
    }

    private void pickPdf(File target) {
        wanted = target;
        Uri folder = DocumentsContract.buildDocumentUri("com.android.externalstorage.documents",
                "primary:" + Environment.DIRECTORY_DOWNLOADS + "/TDocumentos/" + target.getParentFile().getName());
        pick(new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(Documents.PDF)
                .putExtra(DocumentsContract.EXTRA_INITIAL_URI, folder), PICK_DOCUMENT);
    }

    private boolean pick(Intent intent, int code) {
        try {
            startActivityForResult(intent, code);
            return true;
        } catch (ActivityNotFoundException e) {
            toast("Este celular no tiene un selector de archivos.");
            return false;
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        if (code == PICK_ATTACHMENT && attachment != null) {
            attachment.onReceiveValue(chosen(result, data));
            attachment = null;
        } else if (code == PICK_DOCUMENT && result == RESULT_OK && data != null && data.getData() != null && wanted != null) {
            File target = wanted;
            Uri source = data.getData();
            new Thread(() -> {
                String error = Documents.receive(this, source, target);
                runOnUiThread(() -> alert(error == null ? "Listo. Ahora vuelve a cargarlo en el SGD." : error));
            }).start();
        }
    }

    private static Uri[] chosen(int result, Intent data) {
        if (result != RESULT_OK || data == null) return null;
        if (data.getClipData() == null) return data.getData() == null ? null : new Uri[] {data.getData()};
        Uri[] uris = new Uri[data.getClipData().getItemCount()];
        for (int i = 0; i < uris.length; i++) uris[i] = data.getClipData().getItemAt(i).getUri();
        return uris;
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (pages.peek().canGoBack()) pages.peek().goBack();
        else if (pages.size() > 1) closePage();
        // Al segundo plano, sin perder la sesión.
        else moveTaskToBack(true);
    }

    @Override
    protected void onResume() {
        super.onResume();
        isVisible = true;
        if (isLost) connect(link);
    }

    @Override
    protected void onPause() {
        isVisible = false;
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (isFinishing()) {
            Core.stop();
            stopService(new Intent(this, SessionService.class));
        }
        while (!pages.isEmpty()) closePage();
        super.onDestroy();
    }

    private void toast(String text) {
        Toast.makeText(this, text, Toast.LENGTH_LONG).show();
    }

    private void alert(String text) {
        if (!isFinishing()) new AlertDialog.Builder(this).setMessage(text).setPositiveButton("Entendido", null).show();
    }
}
