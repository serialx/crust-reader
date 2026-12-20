#pragma once

#include <HalStorage.h>
#include <WebServer.h>
#include <WebSocketsServer.h>
#include <lwip/sockets.h>
#include <xp_web.h>

#include <memory>
#include <string>
#include <vector>

class CrossPointWebServer : private XpWebLifecycle {
  friend struct WebLifeBridge;
  friend struct WebStatusBridge;
  friend struct WebFileBridge;
  friend struct WebConfigBridge;
  friend struct WebFontBridge;
  friend struct WebPluginBridge;
  friend struct WebJobBridge;
  friend struct WebRpcBridge;
  friend struct WebRelayBridge;
  friend struct WebCryptoBridge;
  friend struct WebFetchBridge;

 public:
  struct WsUploadStatus {
    bool inProgress = false;
    size_t received = 0;
    size_t total = 0;
    std::string filename;
    std::string lastCompleteName;
    size_t lastCompleteSize = 0;
    unsigned long lastCompleteAt = 0;
  };

  // Used by POST upload handler
  struct UploadState {
    HalFile file;
    String fileName;
    String path = "/";
    String stagedPath;  // Retained until close or abort so cleanup needs no allocation.
    mutable XpWebUpload policy{};
    bool requestFailed = false;
    String error = "";

    // Upload write buffer - batches small writes into larger SD card operations
    // 4KB is a good balance: large enough to reduce syscall overhead, small enough
    // to keep individual write times short and avoid watchdog issues
    static constexpr size_t UPLOAD_BUFFER_SIZE = 4096;  // 4KB buffer
    std::unique_ptr<uint8_t[]> buffer;

  } upload;

  CrossPointWebServer();
  ~CrossPointWebServer();

  // Start the web server (call after WiFi is connected)
  void begin();

  // Stop the web server
  void stop();

  // Call this periodically to handle client requests
  void handleClient();

  // Check if server is running
  bool isRunning() const { return running; }

  WsUploadStatus getWsUploadStatus() const;

  // An HTTP upload holds handleClient() until its body is read, so this is polled on each chunk.
  // Returning true drops the client: the upload aborts and its partial file is removed.
  void setUploadCancelCheck(std::function<bool()> check) { uploadCancelCheck = std::move(check); }

 private:
  std::unique_ptr<WebServer> server = nullptr;
  std::unique_ptr<WebSocketsServer> wsServer = nullptr;
  uint16_t port = 80;
  uint16_t wsPort = 81;  // WebSocket port
  int discoverySocket = -1;
  void openDiscoverySocket();
  void closeDiscoverySocket();
  std::function<bool()> uploadCancelCheck;
  bool dropUploadIfCancelled() const;

  // WebSocket upload state
  void onWebSocketEvent(uint8_t num, WStype_t type, uint8_t* payload, size_t length);
  static void wsEventCallback(uint8_t num, WStype_t type, uint8_t* payload, size_t length);
  void abortWsUpload(const char* tag);

  // Request handlers
  void handleRoot() const;
  void handleJszip() const;
  void handleNotFound() const;
  void handleStatus() const;
  void handleFileList() const;
  void handleFileListData() const;
  void handleDownload() const;
  void handleUpload(UploadState& state) const;
  void handleUploadPost(UploadState& state) const;
  void handleCreateFolder() const;
  void handleRename() const;
  void handleMove() const;
  void handleDelete() const;

  // Settings handlers
  void handleSettingsPage() const;
  void handleGetSettings() const;
  void handlePostSettings();

  // Font management handlers
  void handleFontsPage() const;
  void handleFontList() const;
  void handleFontUpload();
  void handleFontUploadData();
  void handleFontDelete();

  // Font upload state
  struct FontUploadState {
    HalFile file;
    std::string familyName;
    std::string filePath;
    XpWebFontUpload policy{};
    static constexpr size_t BUFFER_SIZE = 4096;
    std::unique_ptr<uint8_t[]> buffer;

  } fontUpload;

  // OPDS server handlers
  void handleGetOpdsServers() const;
  void handlePostOpdsServer();
  void handleDeleteOpdsServer();

  // Wi-Fi credential handlers
  void handleGetWifiNetworks() const;
  void handlePostWifiNetwork();
  void handleDeleteWifiNetwork();

  void handlePluginList() const;  // GET  /api/plugins   -> discovered plugins
  void handlePluginFile() const;  // GET  /plugin?name&file -> serve SD file
  void handleRelay();             // POST /api/relay     -> device makes an HTTP(S) call
  void handleCrypto();            // POST /api/crypto    -> generic crypto primitive (base64 I/O)
  void handleFetch();             // POST /api/fetch     -> device downloads a URL to SD
  void handleBookKey();           // POST /api/book-key  -> store a protected book's wrapped content key
  void handlePluginFs();          // POST /api/plugin-fs -> plugin writes a small file to SD
  void handlePluginFsUpload();    // its multipart file part, streamed to <path>.tmp

  // One /api/plugin-fs write in flight: chunks land in `tmp`, which replaces
  // `path` only after a complete, non-empty body.
  struct PluginFsUploadState {
    HalFile file;
    std::string path, tmp;
    XpWebPluginUpload policy{};
  } pluginFsUpload;

  // Rust owns queue policy and this fixed storage for the web-session lifetime.
  std::unique_ptr<XpWebJobQueue> pluginJobs;
  void handlePluginRunnerPage() const;  // GET /plugins-run -> headless executor page
  void handlePluginJobSubmit();         // POST /api/plugin-jobs          -> {id}
  void handlePluginJobClaim();          // GET  /api/plugin-jobs/claim    -> next pending job for a plugin
  void handlePluginJobComplete();       // POST /api/plugin-jobs/complete -> executor posts the outcome
  void handlePluginJobStatus();         // GET  /api/plugin-jobs/status   -> external caller polls

  // An outbound transfer blocks the serving task for its whole duration, so
  // the WebSocket server and discovery UDP cannot answer anyone until it
  // finishes; their buffers are worth more as TLS headroom (4.4KB heap floor
  // measured with them resident during a large transfer).
  class RouteHandler;
  void registerRoutes();
  void suspendTransferServices();
  void resumeTransferServices();
};
