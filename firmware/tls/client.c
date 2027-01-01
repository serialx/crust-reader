// No network or file API is exposed here. The Rust owner binds its
// transport only for the duration of a synchronous library call.
#include <stdlib.h>
#include <wolfssl/wolfcrypt/settings.h>
#include <wolfssl/ssl.h>
#include <wolfssl/wolfcrypt/memory.h>

extern int crust_tls_recv(WOLFSSL*, char*, int, void*);
extern int crust_tls_send(WOLFSSL*, char*, int, void*);
extern time_t crust_tls_epoch(void);
extern void crust_tls_alloc_failed(void);

static void* allocate(size_t size) {
  void* result = malloc(size);
  if (size && !result) crust_tls_alloc_failed();
  return result;
}

static void* resize(void* block, size_t size) {
  void* result = realloc(block, size);
  if (size && !result) crust_tls_alloc_failed();
  return result;
}

time_t crust_tls_time(time_t* timer) {
  time_t now = crust_tls_epoch();
  if (timer) *timer = now;
  return now;
}

WOLFSSL* crust_tls_new(const char* host, unsigned short len, int fallback) {
  if (wolfSSL_SetAllocators(allocate, free, resize) != 0 || wolfSSL_Init() != WOLFSSL_SUCCESS) return NULL;
  WOLFSSL_METHOD* method = fallback ? wolfTLSv1_2_client_method() : wolfSSLv23_client_method();
  WOLFSSL_CTX* ctx = method ? wolfSSL_CTX_new(method) : NULL;
  WOLFSSL* ssl = NULL;
  if (ctx) {
    // SecureNet callers use setInsecure. There is no trust store.
    wolfSSL_CTX_set_verify(ctx, WOLFSSL_VERIFY_NONE, NULL);
    wolfSSL_SetIORecv(ctx, crust_tls_recv);
    wolfSSL_SetIOSend(ctx, crust_tls_send);
    ssl = wolfSSL_new(ctx);
    wolfSSL_CTX_free(ctx);
  }
  if (!ssl) {
    wolfSSL_Cleanup();
    return NULL;
  }
  wolfSSL_UseSNI(ssl, WOLFSSL_SNI_HOST_NAME, host, len);
  wolfSSL_UseKeyShare(ssl, WOLFSSL_ECC_X25519);
  wolfSSL_UseMaxFragment(ssl, WOLFSSL_MFL_2_11);
  return ssl;
}

void crust_tls_drop(WOLFSSL* ssl) {
  wolfSSL_free(ssl);
  wolfSSL_Cleanup();
}
void crust_tls_bind(WOLFSSL* ssl, void* io) {
  wolfSSL_SetIOReadCtx(ssl, io);
  wolfSSL_SetIOWriteCtx(ssl, io);
}

_Static_assert(WOLFSSL_CBIO_ERR_CONN_RST == -3 && WOLFSSL_CBIO_ERR_CONN_CLOSE == -5 &&
               WOLFSSL_CBIO_ERR_GENERAL == -1, "update the transport result mapping");
