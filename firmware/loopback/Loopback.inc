int main(int argc, char** argv) {
  assert(argc == 2);
  std::string mode = argv[1];
  host::now = 1000;
  host::connected = true;
  host::add("/", "", true);
  host::add("/books", "", true);
  host::add("/books/a.epub", "original");
  host::add("/book.epub", "abc");
  if (mode == "full") host::writeLimit = 0;
  if (mode == "oom" || mode == "tls") {
    host::failOperation = mode == "tls" ? "tls" : "alloc";
    host::failAfter = 0;
  }
  WiFi.mode = mode == "ap" ? 2 : 1;
  assert(xp_test_web_pumps(30000));
  assert(!live);
}
