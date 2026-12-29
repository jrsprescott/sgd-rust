package pe.sgd.movil;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.RectF;
import android.graphics.pdf.PdfRenderer;
import android.os.ParcelFileDescriptor;
import android.util.LruCache;
import android.view.GestureDetector;
import android.view.MotionEvent;
import android.view.ScaleGestureDetector;
import android.view.View;
import android.widget.OverScroller;
import android.widget.TextView;
import java.io.File;
import java.io.IOException;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Páginas una debajo de otra, con desplazamiento y zoom. Solo guarda dibujadas las cercanas. */
final class PdfView extends View {
    private static final int GAP = 16;
    private static final float MAX_ZOOM = 5;
    /** Ancho máximo de una página dibujada: más nítido que esto agotaría la memoria. */
    private static final int MAX_WIDTH = 2400;

    private final PdfRenderer pdf;
    private final TextView title;
    private final String name;
    /** Alto de cada página por unidad de ancho. */
    private final float[] ratio;
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Set<Integer> asked = new HashSet<>();
    private final LruCache<Integer, Bitmap> drawn;
    private final OverScroller scroller;
    private final GestureDetector gestures;
    private final ScaleGestureDetector pinch;
    private float zoom = 1, left, top;

    PdfView(Context context, File file, TextView title) throws IOException {
        super(context);
        this.title = title;
        name = file.getName();
        ParcelFileDescriptor source = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
        try {
            pdf = new PdfRenderer(source);
        } catch (IOException | RuntimeException e) {
            source.close();
            throw e;
        }
        ratio = new float[pdf.getPageCount()];
        for (int i = 0; i < ratio.length; i++) {
            try (PdfRenderer.Page page = pdf.openPage(i)) {
                ratio[i] = (float) page.getHeight() / page.getWidth();
            }
        }
        int memory = (int) Math.min(Runtime.getRuntime().maxMemory() / 3, 200L << 20);
        drawn = new LruCache<>(memory) {
            @Override protected int sizeOf(Integer page, Bitmap bitmap) { return bitmap.getByteCount(); }
        };
        setBackgroundColor(Color.rgb(224, 226, 229));
        scroller = new OverScroller(context);
        pinch = new ScaleGestureDetector(context, new ScaleGestureDetector.SimpleOnScaleGestureListener() {
            @Override public boolean onScale(ScaleGestureDetector d) {
                zoomTo(zoom * d.getScaleFactor(), d.getFocusX(), d.getFocusY());
                return true;
            }
            @Override public void onScaleEnd(ScaleGestureDetector d) { sharpen(); }
        });
        gestures = new GestureDetector(context, new GestureDetector.SimpleOnGestureListener() {
            @Override public boolean onDown(MotionEvent e) { scroller.forceFinished(true); return true; }
            @Override public boolean onScroll(MotionEvent a, MotionEvent b, float dx, float dy) {
                left += dx; top += dy; limit(); invalidate();
                return true;
            }
            @Override public boolean onFling(MotionEvent a, MotionEvent b, float vx, float vy) {
                scroller.fling((int) left, (int) top, (int) -vx, (int) -vy, 0, maxLeft(), 0, maxTop());
                postInvalidateOnAnimation();
                return true;
            }
            @Override public boolean onDoubleTap(MotionEvent e) {
                zoomTo(zoom > 1.2f ? 1 : 2.5f, e.getX(), e.getY());
                sharpen();
                return true;
            }
        });
    }

    private float height(int page) { return getWidth() * zoom * ratio[page] + GAP; }
    private int maxLeft() { return (int) Math.max(0, getWidth() * (zoom - 1)); }
    private int maxTop() {
        float total = 0;
        for (int i = 0; i < ratio.length; i++) total += height(i);
        return (int) Math.max(0, total - getHeight());
    }

    private void limit() {
        left = Math.max(0, Math.min(left, maxLeft()));
        top = Math.max(0, Math.min(top, maxTop()));
    }

    private void zoomTo(float value, float x, float y) {
        float next = Math.max(1, Math.min(value, MAX_ZOOM)), by = next / zoom;
        zoom = next;
        left = (left + x) * by - x;
        top = (top + y) * by - y;
        limit();
        invalidate();
    }

    /** Vuelve a dibujar las páginas visibles con el detalle del zoom actual. */
    private void sharpen() { asked.clear(); invalidate(); }

    @Override
    protected void onSizeChanged(int w, int h, int oldW, int oldH) {
        if (oldW > 0) top = top * w / oldW;
        limit();
        sharpen();
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        pinch.onTouchEvent(e);
        if (!pinch.isInProgress()) gestures.onTouchEvent(e);
        return true;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (scroller.computeScrollOffset()) {
            left = scroller.getCurrX();
            top = scroller.getCurrY();
            postInvalidateOnAnimation();
        }
        float y = -top;
        int current = -1;
        for (int i = 0; i < ratio.length; i++) {
            float h = height(i);
            if (y + h > 0 && y < getHeight()) {
                if (current < 0 && y + h > getHeight() / 3f) current = i;
                RectF area = new RectF(-left, y, getWidth() * zoom - left, y + h - GAP);
                Bitmap bitmap = drawn.get(i);
                if (bitmap == null) canvas.drawRect(area, Ui.WHITE);
                else canvas.drawBitmap(bitmap, null, area, Ui.SMOOTH);
                ask(i, bitmap);
            }
            y += h;
        }
        if (current >= 0) title.setText((current + 1) + "/" + ratio.length + "  " + name);
    }

    private void ask(int page, Bitmap now) {
        int width = Math.min((int) (getWidth() * zoom), MAX_WIDTH);
        if (now != null && now.getWidth() == width || !asked.add(page) || worker.isShutdown()) return;
        worker.execute(() -> {
            Bitmap bitmap = Bitmap.createBitmap(width, Math.max(1, Math.min((int) (width * ratio[page]), 8000)), Bitmap.Config.ARGB_8888);
            bitmap.eraseColor(Color.WHITE);
            Matrix matrix = new Matrix();
            try (PdfRenderer.Page p = pdf.openPage(page)) {
                matrix.setScale((float) bitmap.getWidth() / p.getWidth(), (float) bitmap.getHeight() / p.getHeight());
                p.render(bitmap, null, matrix, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY);
            }
            post(() -> { drawn.put(page, bitmap); asked.remove(page); invalidate(); });
        });
    }

    void close() {
        worker.execute(pdf::close);
        worker.shutdown();
    }
}
