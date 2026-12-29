package pe.sgd.movil;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/** Mantiene la conexión con el SGD mientras el usuario edita el documento en otra aplicación. */
public final class SessionService extends Service {
    private static final String CHANNEL = "sesion";

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(
                new NotificationChannel(CHANNEL, "Conexión con el SGD", NotificationManager.IMPORTANCE_LOW));
        Intent open = new Intent(this, MainActivity.class);
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.aviso)
                .setContentTitle("Conectado con el SGD")
                .setContentText("Toca para volver al sistema")
                .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
                .setOngoing(true)
                .build();
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        } else {
            startForeground(1, notification);
        }
        return START_NOT_STICKY;
    }

    /** Android limita las horas de este servicio; al agotarse hay que terminarlo. */
    @Override
    public void onTimeout(int id, int type) {
        stopSelf();
    }

    @Override
    public void onTaskRemoved(Intent intent) {
        Core.stop();
        stopSelf();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
