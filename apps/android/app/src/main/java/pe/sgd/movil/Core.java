package pe.sgd.movil;

/** Núcleo en Rust ({@code apps/android/nucleo}). Los errores vuelven como texto para el usuario, o nulo. */
final class Core {
    static { System.loadLibrary("sgd"); }

    /** Lo que pide el núcleo, desde su propio hilo. */
    interface Listener {
        void open(String path);
        void openFolder(String unused);
        void missing(String path);
        void status(String text);
        void finished(String error);
    }

    /** Páginas de ingreso de los SGD, una por línea. */
    static native String sites();
    static native String start(String link, String folder, String hidden, String device, Listener listener);
    static native void stop();
    static native String receive(String folder, String hidden, String source, String target);

    private Core() {}
}
