package pe.sgd.movil;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Piezas comunes de las pantallas. */
final class Ui {
    static final Paint WHITE = new Paint();
    static final Paint SMOOTH = new Paint(Paint.FILTER_BITMAP_FLAG);
    static { WHITE.setColor(Color.WHITE); }

    static int dp(Activity activity, int value) {
        return Math.round(value * activity.getResources().getDisplayMetrics().density);
    }

    /** Pantalla que deja libre lo que ocupan la barra de estado, la de navegación y el teclado. */
    @SuppressWarnings("deprecation")
    static LinearLayout screen(Activity activity) {
        LinearLayout screen = new LinearLayout(activity);
        screen.setOrientation(LinearLayout.VERTICAL);
        screen.setBackgroundColor(Color.WHITE);
        // Fondo blanco: los iconos del sistema van oscuros.
        screen.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            // En horizontal, sin una franja negra al lado de la cámara.
            WindowManager.LayoutParams window = activity.getWindow().getAttributes();
            window.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            activity.getWindow().setAttributes(window);
            screen.setOnApplyWindowInsetsListener((view, insets) -> {
                android.graphics.Insets used = insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                view.setPadding(used.left, used.top, used.right, used.bottom);
                return WindowInsets.CONSUMED;
            });
        } else {
            screen.setFitsSystemWindows(true);
        }
        return screen;
    }

    static boolean isWide(Activity activity) {
        return activity.getResources().getConfiguration().orientation == Configuration.ORIENTATION_LANDSCAPE;
    }

    static LinearLayout bar(Activity activity) {
        LinearLayout bar = new LinearLayout(activity);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setPadding(dp(activity, 16), 0, dp(activity, 12), 0);
        return bar;
    }

    /** En horizontal sobra ancho y falta alto: la barra es más baja. */
    static LinearLayout.LayoutParams barSize(Activity activity) {
        return new LinearLayout.LayoutParams(-1, dp(activity, isWide(activity) ? 48 : 60));
    }

    static TextView title(Activity activity, String text) {
        TextView title = new TextView(activity);
        title.setText(text);
        title.setTextColor(activity.getColor(R.color.marino));
        title.setTextSize(17);
        title.setTypeface(Typeface.SERIF, Typeface.BOLD);
        title.setSingleLine();
        title.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        return title;
    }

    /** Botón cuadrado con borde. */
    static ImageButton icon(Activity activity, int image, String name) {
        ImageButton button = new ImageButton(activity);
        button.setImageResource(image);
        button.setImageTintList(activity.getColorStateList(R.color.marino));
        button.setContentDescription(name);
        button.setTooltipText(name);
        button.setBackground(touchable(activity, outlined(activity)));
        LinearLayout.LayoutParams size = new LinearLayout.LayoutParams(dp(activity, 40), dp(activity, 40));
        size.setMarginStart(dp(activity, 8));
        button.setLayoutParams(size);
        return button;
    }

    /** Botón ancho de la barra inferior: relleno si es el principal, con borde si no. */
    static TextView action(Activity activity, String name, boolean isMain) {
        int green = activity.getColor(R.color.verde);
        TextView action = new TextView(activity);
        action.setText(name);
        action.setTextColor(isMain ? Color.WHITE : green);
        action.setTextSize(14);
        action.setTypeface(Typeface.DEFAULT_BOLD);
        action.setGravity(Gravity.CENTER);
        GradientDrawable shape = round(isMain ? green : Color.WHITE, dp(activity, 12));
        shape.setStroke(dp(activity, 1), green);
        action.setBackground(touchable(activity, shape));
        return action;
    }

    /** Línea de color bajo la barra. */
    static View line(Activity activity) {
        View line = new View(activity);
        line.setBackgroundColor(activity.getColor(R.color.marca));
        line.setLayoutParams(new LinearLayout.LayoutParams(-1, dp(activity, 2)));
        return line;
    }

    private static GradientDrawable outlined(Activity activity) {
        GradientDrawable shape = round(Color.WHITE, dp(activity, 10));
        shape.setStroke(dp(activity, 1), activity.getColor(R.color.linea));
        return shape;
    }

    private static RippleDrawable touchable(Activity activity, GradientDrawable shape) {
        return new RippleDrawable(activity.getColorStateList(R.color.linea), shape, null);
    }

    static GradientDrawable round(int color, float radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(radius);
        return shape;
    }

    private Ui() {}
}
