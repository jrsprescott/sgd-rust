package pe.sgd.movil;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Toast;
import java.io.File;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

/** Recibe el documento que se comparte desde Word y le pone el nombre que espera el SGD. */
public final class ReceiveActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Uri source = getIntent().getParcelableExtra(Intent.EXTRA_STREAM);
        if (source == null || !"content".equals(source.getScheme())) {
            end("No llegó ningún documento.");
            return;
        }
        String type = getContentResolver().getType(source);
        boolean isPdf = Documents.PDF.equals(type == null ? getIntent().getType() : type);
        Set<File> targets = new LinkedHashSet<>();
        for (File draft : Documents.drafts(this)) {
            String name = draft.getName();
            int dot = name.lastIndexOf('.');
            if (dot > 0) targets.add(new File(draft.getParentFile(), name.substring(0, dot) + (isPdf ? ".pdf" : ".docx")));
        }
        if (targets.isEmpty()) {
            end("Primero genera el documento en el SGD; luego comparte aquí su PDF.");
            return;
        }
        List<File> list = new ArrayList<>(targets);
        String[] names = list.stream().map(File::getName).toArray(String[]::new);
        new AlertDialog.Builder(this)
                .setTitle("¿De qué documento es?")
                .setItems(names, (dialog, i) -> save(source, list.get(i)))
                .setNegativeButton("Cancelar", (dialog, i) -> finish())
                .setOnCancelListener(dialog -> finish())
                .show();
    }

    private void save(Uri source, File target) {
        new Thread(() -> {
            String error = Documents.receive(this, source, target);
            runOnUiThread(() -> {
                if (error == null) startActivity(new Intent(this, MainActivity.class));
                end(error == null ? "Listo. Ahora cárgalo en el SGD: " + target.getName() : error);
            });
        }).start();
    }

    private void end(String text) {
        Toast.makeText(getApplicationContext(), text, Toast.LENGTH_LONG).show();
        finish();
    }
}
