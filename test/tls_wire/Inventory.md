# Reader HTTP and crypto inventory

Line numbers refer to reader `39257160` and SDK `91af3399`. SDK paths start at
`freeink-sdk/libs`. Rust paths below start at `rust/crates/xp-ffi/src` unless
marked otherwise. [Wire data](http.json) gives literal examples including
header order. A profile names a request shape at a transport boundary.
Several activities can call the same transport.

## Shared HTTP and TLS rules

* `network/SecureNet/include/SecureHttpClient.h:120-142,470-517,573-604,770-795`
  emits HTTP/1.1, path with query, Host (port only if nondefault), User-Agent,
  Connection (keep-alive by default), optional Basic, then appended headers
  and Content-Length for a nonempty payload or a streamed upload. Normal
  requests have no automatic Accept or Content-Type. No caller enables the
  built-in redirect follower. The default agent is `FreeInk-ESP32`.
* The same file at 227-343,519-558,630-758 handles every response. One
  timeout window covers the entire status and header block. Limits are 64
  headers, 8,192 wire bytes including status and delimiters, 4,096 bytes
  per line before LF. Long Content-Security-Policy fields can be discarded
  within that total. Header failure returns -1. HEAD, 204 and 304 skip the
  body. Chunked takes precedence over length, then fixed length or read to
  close for identity or absent encoding. Other encodings mark incomplete.
  Reads use up to 2,048 bytes and reset the body deadline on progress.
  There is no general body cap. A short body can return the HTTP code with
  responseComplete false. Only complete framed responses can reuse an open
  same-scheme, host and port connection. Failed write or missing status on
  reuse gets one fresh attempt, even for a POST. Fresh requests have no such
  retry. Client destruction calls end (line 65).
* `network/SecureNet/src/SecureClient.cpp:45-63,75-175,215-231,269-283`
  resolves first, sets a TCP timeout, creates a new context and SSL per
  attempt, polls nonblocking handshake I/O every 5 ms with its own deadline
  and abort callback, sends SNI, and skips certificate and hostname checks
  for these callers. No ALPN or explicit session restoration. TLS can stay
  open across HTTP requests. A failed handshake after TCP success gets a
  fresh TLS 1.2 attempt unless cancelled. DNS and initial TCP failures do
  not. `platformio.ini:81-123` and `scripts/patch_wolfssl.py:7-28,77-105`
  supply the client build settings and buffer patches.
* [ClientHello captures](hello.json) show legacy 0303, offered 0304/0303,
  X25519 initial share, groups 0019/0018/0017/001d/0015/0100,
  max_fragment_length 03 (2 KiB), no ALPN and no resumed sessions. The
  P-256 server gets a second TLS 1.3 hello with share 0017. The separate
  TLS 1.2 fallback omits supported_versions and key_share. The **small** server
  requires that fragment request. The **large** server ignores it.
  `SecureClient.cpp:184-207` can preallocate 16,704 bytes on one connection
  if large records remain possible. Only the SDK resumable GET explicitly
  enables this in the reader paths below. See `SecureHttpClient.h:250,763`
  and `network/SecureNet/include/ResumableFetch.h:99`.

## HttpDownloader callers

`src/network/HttpDownloader.cpp:59-113`, `src/network/HttpTransfer.cpp:23-78`
and `http_transfer/transfer.rs:55-60,234-316` give all of these 60 s,
insecure TLS, `CrossPoint-ESP32-<version>`, a fresh client per attempt,
Basic only with both fields and no catalog bearer, then custom headers.
GET follows 301/302/303/307/308 up to five hops. Credentials and user headers
are sent only on the starting origin. Catalog Accept and Accept-Language
survive an origin change. Body handling depends on the transfer mode.

* **Catalog GET** streams 2xx and optionally 401, with no Range. It tests
  status and sink refusal, so an incomplete 200 can count as success
  (`transfer.rs:571-664`, `opds-basic/short`).
* **Resumable GET** streams or stages to a file. At most 20 transfer
  attempts, three consecutive attempts without progress, redirects excluded.
  Stops on non-2xx after redirect handling. A partial 2xx resumes with
  `Range: bytes=N-`. Validates Content-Range start, total and length. On
  ignored Range (200), files restart and streaming sinks fail. There is no
  fixed overall byte cap here. See `transfer.rs:111-187,321-406,460-539`.
* **Form POST** sends application/x-www-form-urlencoded, captures at most
  4,096 bytes of any status and can accept a short 2xx. **File POST** uses
  the supplied type, requires nonempty 2xx and checks known length. Neither
  follows nor resumes (`transfer.rs:190-219,408-450,495-532`).

| Profiles and source | Request, additional limits and application retries |
| --- | --- |
| opds-basic, opds-bearer, opds-indirect, opds-search, opds-probe · `src/network/OpdsHttpTransport.cpp:8-29`, `network/Opds/src/OpdsClient.cpp:17-23,82-152,159-230` | Catalog GET to configured feed, publication, indirect link, search description or 401 probe. Feed prefers OPDS JSON over Atom, publication prefers OPDS publication JSON. Both send UI language when set. Custom headers only on the configured origin, probe without login. Feed can refresh first then reauthenticate on same-origin 401 through two retries. Publication/indirect capture 16 KiB, auth document 8 KiB. Feed and search parse incrementally. Feed has at most 62 entries (`network/Opds/include/OpdsEntry.h:80-101`). |
| form, refresh · `network/Opds/src/OpdsClient.cpp:245-250,299-303` | Form POST to resolved token or refresh link with grant_type and percent-encoded username/password or refresh_token. |
| book, cover · `src/activities/browser/OpdsBookBrowserActivity.cpp:442-498,865-890`, `src/activities/CatalogActivity.cpp:176-191` | Resumable GET to acquisition or cover URL with download credentials including optional appended bearer. Book can reauthenticate once on a direct same-origin 401. |
| opds-license, fulfill, unlock · same browser file at 532-548,569-570,606-642,701-703 and `book/ContentProtection/include/LcpLicense.h:26-27` | Catalog GET to license href, capped at 256 KiB. File POST verbatim license to lcp.freeink.org/fulfill with application/vnd.readium.lcp.license.v1.0+json. Form POST JSON device_id, user_key and license to /unlock. Re-enroll and retry once on 401. |
| enroll · `src/network/LcpDevice.cpp:28-29,54-68`, `web_jobs/lcp.rs:108-122` | Form POST JSON release_key and base64 pubkey to lcp.freeink.org/enroll. Disabled without a release key. Fixture calls postForm directly with empty fields. |
| ota-check, ota-download · `src/network/OtaUpdater.cpp:16,74-80`, `ota.rs:107-159,174-207` | Resumable GET api.github.com/repos/serialx/crust-reader/releases/latest, then asset URL from metadata, both streaming. Parser buffers tag 32, name 48, URL 512 bytes (`lib/JsonParser/ReleaseJsonParser.h:62-72`). Flash writes and image checks are downstream. |
| font-manifest, font · `src/activities/settings/FontDownloadActivity.h:18-30` and `.cpp:169,553-574` | Resumable GET GitHub fonts.json and manifest base plus filename. Font file redirects rewrite HTTPS targets to HTTP. Manifest leaves targets unchanged. |
| hub, plugin-file · `src/activities/settings/PluginHubInstallActivity.cpp:14-17,95-101`, `src/activities/plugins/PluginCatalogActivity.cpp:1593,1629-1703` | Resumable GET pluginhub.crosspointreader.com/{manifest.json,device.json,plugin.js,README.md}, bundle files or escaped final item URL with optional Basic and manifest headers. Password-grant downloads can refresh and retry on 401/403. |

## Other transports

These have no redirects, ranges or retries beyond the shared behavior unless specified.
All three sync paths use the configured base, default `https://sync.crosspointreader.com`
or legacy `https://sync.koreader.rocks:443`. Bare server names get `http://`
(`rust/crates/xp-core/src/sync/credentials.rs:4-14`,
`lib/KOReaderSync/KOReaderCredentialStore.cpp:182-188`).

| Profiles and source | Request and policy |
| --- | --- |
| implicit · `network/Opds/src/OpdsImplicitAuth.cpp:15-42,58-140` | Fresh 30 s client per step, same versioned agent. GET authorize URL adding missing response_type, client_id and redirect_uri. Form POST to HTML action, host cookies, one password submission. Follows 3xx Location as GET through up to ten steps total including opds:// callback, retains first 16 KiB per page. |
| ko-auth, ko-create, ko-get, ko-update, ko-rich · `lib/KOReaderSync/KOReaderSyncClient.cpp:145-185,246-251`, `sync/protocol.rs:67-80,107-206,304-393` | Single client per operation, default agent and 15 s. Configured base plus GET /users/auth, POST /users/create, GET /syncs/progress/{hash}?position_kinds=locator,percentage or PUT /syncs/progress. Up to two custom headers then KOReader v1 JSON Accept, x-auth-user, x-auth-key (MD5), Basic. Create omits auth headers and posts username and MD5 password. POST/PUT use JSON. PUT sends document, progress, percentage, device, device_id, optional metadata and rich position. Buffers whole response, checks code and parses progress. No completion check. |
| sync-probe, sync-get, sync-put, sync-session, sync-auth · `src/sync/SyncRequest.cpp:11-57`, `SyncRequest.h:11`, `SyncEngine.cpp:25-30`, `BookmarkSync.cpp:46-51`, `ReadingSessionLog.cpp:25-28,172-246` | Reused default client, 15 s. GET /api/v1/bookmarks/{hash}?cursor=0&limit=1 then ?limit=10&cursor=N. PUT items to bookmark path or device_id, items and optional device_time to /api/v1/stats/sessions (20 per batch, ten batches). Custom headers, x-auth-user/key, Basic unless overridden, JSON Content-Type even on GET. Requires complete 200. Request and response each below 32 KiB. |
| clip-get, clip-put · `src/clippings/ClippingSync.cpp:19-54,78-125`, `app/clippings/wire.rs:47-107` | Same header, timeout, reuse and buffer rules. GET /api/v1/clippings/{hash}?cursor=0&limit=1&format=reader, PUT one item or deletion per request, GET ?limit=1&format=reader&cursor=N pages. Checks sync_version and accepted. |
| catalog, mint, index, browse, details · `src/util/PluginHttpIo.cpp:25-45,248-272,312-354`, `src/activities/plugins/PluginCatalogActivity.cpp:53-67,393-416,446-491,672,800-801,985-1029,1407-1466,1501,1644-1655,1988` | Reused CrossPoint agent, 30 s. Escape URL, connect before adding manifest headers. Manifest method, body and URL for auth/poll (default POST), browse and item lookup. GET list index and details. Request budget 16 KiB (`PluginCatalogTemplate.h:13`), API response 48 KiB, mint 8 KiB, index 16 KiB, browse file 1 MiB, details 24 KiB. Complete 4xx bodies retained. Password grant may refresh once on 401/403. Device code polls default every 5 s for 900 s, minima 3 s and 60 s. |
| event, event-file · `src/util/PluginEventIo.cpp:39,485-487,526-542`, `plugin.rs:600` | Same plugin transport, temporary client, event-substituted URL, headers and body. 8 KiB response or 1 MiB file. Password grant can mint and retry on 401/403. |
| relay · `src/network/CrossPointWebServer.cpp:1596-1626`, `src/util/PluginHttpIo.cpp:274-310`, `web/rpc.rs:113-148` | Same temporary plugin client, caller URL, method (default GET), headers and body, streaming response capped at 64 KiB. |
| fetch, fetch-post · `src/network/CrossPointWebServer.cpp:1764-1782,1818-1845`, `web/fetch.rs:160-191,231-305`, `network/SecureNet/include/ResumableFetch.h:72-179` | CrossPoint, 60 s. URL and same-origin headers from browser. Bodyless GET uses fresh clients, five redirects and 20 attempts with three stalls, optional offset Range, rewind on ignored Range, optional segment target capped at 4 MiB. GET with body, POST, PUT, PATCH, DELETE use one request, up to 4,096 body bytes, 512 error bytes, complete 2xx required. |

## Non-TLS wolfCrypt calls

The backend below is `book/ContentProtection/src/WolfsslCrypto.cpp`.
The test calls the SDK implementation, the extracted web operations and
the reader's BookKey service. Randomized outputs are checked by decoding,
decrypting or checking key agreement. No generated key is a golden.

| Caller | Operation and backend lines |
| --- | --- |
| `lib/Epub/ContentProtection.cpp:35-36,95`, `book/ContentProtection/src/ProtectedBook.cpp:235-236` | AES-128/256-CBC block decryption, backend 397-411. The book owns framing and inflation. |
| `src/activities/browser/OpdsBookBrowserActivity.cpp:701-703`, `src/network/LcpDevice.cpp:54-56,93-95`, `book/ContentProtection/src/LcpLicense.cpp:86-101,126-155` | SHA-256 of passphrase, AES-256-CBC with XML encryption padding for SDK basic checks, little-endian X25519 generation and agreement, HKDF-SHA256 without supplied salt and info lcp-key-wrap, AES-256-GCM decrypt with 12-byte IV, 16-byte tag and no AAD. Backend 221-223,405-460. Basic checks are additional SDK coverage. |
| `lib/Epub/BookKey.cpp:20-44,69-85`, `rust/crates/xp-core/src/book_io/key.rs:39-85,117-154` | Direct SHA-256 over book-key: plus 32 device bytes, AES-256-GCM both ways with 12-byte IV, 16-byte tag, authenticated FIBK header (13 bytes v1, 14 v2) and 16/32-byte key. IV source is esp_fill_random. |
| `src/network/CrossPointWebServer.cpp:989-995` | Direct SHA-256 of device secret concatenated with plugin identifier. |
| Same file at 1654-1716 and `web/rpc.rs:241-260,302-470,483-493` | /api/crypto random (0–4096 bytes), SHA-1, SHA-256 (backend 207-223), direct AES-128-CBC in-place encryption after Rust PKCS#7 padding, unstripped CBC decrypt. SDK padded encrypt also covered (464-475). Base64 input field limit 64 KiB. |
| Same web bridge at 1697-1715 | RSA raw private operation from PKCS#8, signing with type-1 padding around a 20-byte digest, RSA-1024 generation (65537, SPKI and PKCS#8), X.509 RSA public PKCS#1 v1.5 encryption up to 512 output bytes, PKCS#12 extraction to PKCS#8 and certificate (fixture uses SHA-1, 3DES and RC2-40). Backend 193-203,225-255,256-326,329-395,478-515. Device key generation uses mbedcrypto at 262-294. |
