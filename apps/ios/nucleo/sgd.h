// Núcleo en Rust (apps/ios/nucleo). Los textos van en UTF-8; los que devuelve se liberan con sgd_free.
#pragma once
#include <stdint.h>

// Avisos de una sesión, desde su propio hilo. `text` solo vale durante la llamada y puede ser nulo.
enum { SGD_OPEN = 0, SGD_OPEN_FOLDER = 1, SGD_MISSING = 2, SGD_STATUS = 3, SGD_FINISHED = 4 };
typedef void (*sgd_event)(uint64_t session, int32_t kind, const char *text);

// Páginas de ingreso de los SGD, una por línea.
char *sgd_sites(void);
// Las dos devuelven el error para el usuario, o nulo.
char *sgd_start(uint64_t session, const char *link, const char *folder, const char *hidden, const char *device, sgd_event event);
char *sgd_receive(const char *folder, const char *hidden, const char *source, const char *target);
void sgd_stop(void);
void sgd_free(char *text);
