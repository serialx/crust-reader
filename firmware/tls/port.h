#pragma once
#include <time.h>

unsigned long long crust_tls_micros(void);
time_t crust_tls_time(time_t* timer);
#define XTIME(t) crust_tls_time(t)
#define XTIME_MS(t) (crust_tls_micros() / 1000)
#define HAVE_GMTIME_R

// wolfcrypt/settings.h:470-487 normally supplies these via ARDUINO and ESP32.
#define SIZEOF_LONG_LONG 8
#define NO_WRITEV
#define NO_WOLFSSL_DIR
#define WOLFSSL_NO_CURRDIR
#define TFM_TIMING_RESISTANT
#define ECC_TIMING_RESISTANT
#define WC_RSA_BLINDING
#define WC_NO_CACHE_RESISTANT

#define WOLFSSL_USER_IO
#define CUSTOM_RAND_GENERATE_SEED crust_tls_seed

int crust_tls_seed(unsigned char* output, unsigned int size);
