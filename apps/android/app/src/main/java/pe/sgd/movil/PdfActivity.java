package pe.sgd.movil;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.io.File;
import java.io.IOException;

/** Visor de PDF propio: funciona aunque el celular no tenga ninguna aplicación para abrirlos. */
public final class PdfActivity extends Activity {
    static final String PATH = "path";
    private static final int SAVE = 1;
    private PdfView view;
    private LinearLayout screen, bar, actions;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        File file = new File(String.valueOf(getIntent().getStringExtra(PATH)));
        bar = Ui.bar(this);
        bar.setPadding(Ui.dp(this, 4), 0, Ui.dp(this, 12), 0);
        TextView title = Ui.title(this, file.getName());
        title.setTextSize(15);
        title.setPadding(Ui.dp(this, 12), 0, 0, 0);
        View back = Ui.icon(this, R.drawable.ic_atras, "Volver");
        back.setOnClickListener(v -> finish());
        bar.addView(back);
        bar.addView(title, new LinearLayout.LayoutParams(0, -2, 1));
        actions = new LinearLayout(this);
        actions.setPadding(Ui.dp(this, 8), Ui.dp(this, 8), Ui.dp(this, 8), Ui.dp(this, 8));
        add(R.drawable.ic_compartir, "Compartir", () -> ifFails(Documents.share(this, file)));
        add(R.drawable.ic_guardar, "Guardar", () -> save(file));
        add(R.drawable.ic_abrir, "Abrir con", () -> ifFails(Documents.openWith(this, file)));
        screen = Ui.screen(this);
        screen.addView(bar);
        screen.addView(Ui.line(this));
        try {
            view = new PdfView(this, file, title);
            screen.addView(view, new LinearLayout.LayoutParams(-1, 0, 1));
        } catch (IOException | SecurityException e) {
            // Con contraseña o dañado: quizá otra aplicación sí pueda.
            TextView text = new TextView(this);
            text.setGravity(Gravity.CENTER);
            text.setTextColor(Color.DKGRAY);
            text.setTextSize(17);
            text.setPadding(48, 48, 48, 48);
            text.setText("Este PDF tiene contraseña o está dañado. Prueba con «Abrir con».");
            screen.addView(text, new LinearLayout.LayoutParams(-1, 0, 1));
        }
        arrange();
        setContentView(screen);
    }

    private void add(int image, String name, Runnable action) {
        TextView below = Ui.action(this, name, image == R.drawable.ic_compartir);
        below.setOnClickListener(v -> action.run());
        LinearLayout.LayoutParams size = new LinearLayout.LayoutParams(0, Ui.dp(this, 46), 1);
        size.setMargins(Ui.dp(this, 4), 0, Ui.dp(this, 4), 0);
        actions.addView(below, size);
        View above = Ui.icon(this, image, name);
        above.setOnClickListener(v -> action.run());
        bar.addView(above);
    }

    /** De pie, las acciones van abajo, al alcance del pulgar; en horizontal, en la barra, para dejar alto a la página. */
    private void arrange() {
        boolean isWide = Ui.isWide(this);
        bar.setLayoutParams(Ui.barSize(this));
        for (int i = 2; i < bar.getChildCount(); i++) bar.getChildAt(i).setVisibility(isWide ? View.VISIBLE : View.GONE);
        actions.setVisibility(isWide ? View.GONE : View.VISIBLE);
        if (actions.getParent() == null) screen.addView(actions);
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        arrange();
    }

    /** El usuario elige la carpeta y puede cambiar el nombre. */
    private void save(File file) {
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType(Documents.PDF).putExtra(Intent.EXTRA_TITLE, file.getName());
        try {
            startActivityForResult(intent, SAVE);
        } catch (ActivityNotFoundException e) {
            toast("Este celular no tiene un selector de carpetas.");
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        if (code != SAVE || result != RESULT_OK || data == null || data.getData() == null) return;
        File file = new File(String.valueOf(getIntent().getStringExtra(PATH)));
        Uri target = data.getData();
        new Thread(() -> {
            boolean isSaved = Documents.export(this, file, target);
            runOnUiThread(() -> toast(isSaved ? "Documento guardado." : "No se pudo guardar. Prueba en otra carpeta."));
        }).start();
    }

    private void toast(String text) {
        Toast.makeText(this, text, Toast.LENGTH_LONG).show();
    }

    private void ifFails(boolean isOpen) {
        if (!isOpen) toast("No hay otra aplicación para este documento.");
    }

    @Override
    protected void onDestroy() {
        if (view != null) view.close();
        super.onDestroy();
    }
}
