package pe.sgd.movil;

import android.Manifest;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import androidx.core.content.FileProvider;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Carpeta con los documentos del SGD, y cómo se abren y se reciben de otras aplicaciones. */
final class Documents {
    static final String PDF = "application/pdf";
    static final String DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

    /** Descargas/TDocumentos, donde el usuario los encuentra; sin permiso para usarla, la carpeta privada. */
    static File root(Context context) {
        if (!canShare(context)) return hidden(context);
        File root = new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "TDocumentos");
        return root.isDirectory() || root.mkdirs() ? root : hidden(context);
    }

    /** Carpeta que solo ve esta aplicación: lo que se baja para verlo y lo que otra aplicación entregó. */
    static File hidden(Context context) {
        return new File(context.getFilesDir(), "TDOCUMENTOS");
    }

    /** Hasta Android 10 hay que pedir permiso para escribir en Descargas. */
    static boolean canShare(Context context) {
        return Build.VERSION.SDK_INT >= 30
                || context.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED;
    }

    static boolean isPdf(File file) {
        return file.getName().toLowerCase().endsWith(".pdf");
    }

    static String type(File file) {
        String name = file.getName().toLowerCase();
        if (name.endsWith(".pdf")) return PDF;
        if (name.endsWith(".docx")) return DOCX;
        String extension = name.substring(name.lastIndexOf('.') + 1);
        String type = android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension);
        return type == null ? "application/octet-stream" : type;
    }

    /** Documentos de trabajo, del más reciente al más antiguo. Los de TEMP solo se bajaron para verlos. */
    static List<File> drafts(Context context) {
        Map<String, File> byName = new HashMap<>();
        for (File root : new File[] {hidden(context), root(context)}) {
            File[] years = root.listFiles(f -> f.isDirectory() && !f.getName().equals("TEMP"));
            for (File year : years == null ? new File[0] : years) {
                File[] files = year.listFiles(f -> f.isFile() && f.canRead() && !f.getName().endsWith(".tmp"));
                for (File file : files == null ? new File[0] : files) byName.put(year.getName() + "/" + file.getName(), file);
            }
        }
        List<File> found = new ArrayList<>(byName.values());
        found.sort((a, b) -> Long.compare(b.lastModified(), a.lastModified()));
        return found;
    }

    /** Borra lo que se bajó solo para verlo hace más de una semana. */
    static void clean(Context context) {
        long limit = System.currentTimeMillis() - 7L * 24 * 3600 * 1000;
        File[] files = new File(hidden(context), "TEMP").listFiles(f -> f.isFile() && f.lastModified() < limit);
        if (files != null) for (File file : files) file.delete();
    }

    /** Lo abre en otra aplicación, que puede guardar los cambios si es un documento de trabajo. */
    static boolean openWith(Context context, File file) {
        return launch(context, new Intent(Intent.ACTION_VIEW).setDataAndType(uri(context, file), type(file)), file, null);
    }

    static boolean share(Context context, File file) {
        Uri uri = uri(context, file);
        Intent intent = new Intent(Intent.ACTION_SEND).setType(type(file)).putExtra(Intent.EXTRA_STREAM, uri);
        intent.setClipData(ClipData.newRawUri(null, uri));
        return launch(context, intent, file, "Enviar documento");
    }

    private static Uri uri(Context context, File file) {
        return FileProvider.getUriForFile(context, context.getPackageName() + ".documentos", file);
    }

    private static boolean launch(Context context, Intent intent, File file, String title) {
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (!isPdf(file)) intent.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        try {
            context.startActivity(title == null ? intent : Intent.createChooser(intent, title));
            return true;
        } catch (ActivityNotFoundException e) {
            return false;
        }
    }

    /** Copia el documento, tal cual, a donde eligió el usuario. */
    static boolean export(Context context, File file, Uri target) {
        try (OutputStream out = context.getContentResolver().openOutputStream(target, "wt")) {
            if (out == null) return false;
            Files.copy(file.toPath(), out);
            return true;
        } catch (IOException | SecurityException e) {
            return false;
        }
    }

    /** Copia lo que dio otra aplicación y lo guarda como {@code target}. Devuelve el error, o nulo. */
    static String receive(Context context, Uri source, File target) {
        File partial = new File(context.getCacheDir(), "recibido-" + System.nanoTime() + ".tmp");
        try (InputStream in = context.getContentResolver().openInputStream(source);
                OutputStream out = new FileOutputStream(partial)) {
            if (in == null) throw new IOException("sin contenido");
            byte[] buffer = new byte[64 << 10];
            for (int n; (n = in.read(buffer)) > 0; ) out.write(buffer, 0, n);
        } catch (IOException | SecurityException e) {
            partial.delete();
            return "No se pudo leer el documento. Guárdalo en el celular e inténtalo de nuevo.";
        }
        return Core.receive(root(context).getPath(), hidden(context).getPath(), partial.getPath(), target.getPath());
    }

    private Documents() {}
}
