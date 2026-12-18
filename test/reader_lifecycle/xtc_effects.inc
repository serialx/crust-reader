// The lifecycle trace injects independent turn results. Observe the borrowed
// event values before the command returns. reader_events checks the Rust codec.
static void observeEvent(uint8_t command, const XpXtcEvent& data) {
  using namespace pluginevents;
  const Var book{"book", data.path};
  if (command == XP_UI_READER_BASE_COMMAND_EMIT_OPEN) {
    emit(Event::ReaderOpen, &book, 1);
  } else if (command == XP_UI_READER_BASE_COMMAND_EMIT_EXIT) {
    assert(data.percent == 12 && data.end_percent == 21);
    const Var vars[]{book, {"percent", "12"}, {"end_percent", "21"}};
    emit(Event::ReaderExit, vars, 3);
  } else {
    assert(data.start == 1234 && data.end == 1256 && data.duration == 22 && data.from == 111 && data.to == 222);
    const Var vars[]{book,
                     {"document", data.document},
                     {"start_time", "1234"},
                     {"end_time", "1256"},
                     {"duration_seconds", "22"},
                     {"start_progress_bp", "111"},
                     {"end_progress_bp", "222"},
                     {"progress_scale", "10000"}};
    emit(Event::ReaderSession, vars, 8);
  }
}

static uint8_t runObserved(ReaderActivity& owner, const XpUiReaderBaseServices* native, uint8_t op, uint8_t a,
                           uint8_t b) {
  struct Visit {
    ReaderActivity& owner;
    const XpUiReaderBaseServices& native;
  } visit{owner, *native};
  XpUiReaderBaseServices services{&visit,
                                  [](void* p, uint8_t f) {
                                    auto& n = static_cast<Visit*>(p)->native;
                                    return n.read(n.context, f);
                                  },
                                  [](void* p, uint8_t f, uint32_t v) {
                                    auto& n = static_cast<Visit*>(p)->native;
                                    n.write(n.context, f, v);
                                  },
                                  [](void* p, uint8_t q) -> uint32_t {
                                    auto& n = static_cast<Visit*>(p)->native;
                                    auto value = n.query(n.context, q);
                                    if (q == XP_UI_READER_BASE_QUERY_SUBSCRIBER_SESSION)
                                      return pluginevents::anySubscriber(pluginevents::Event::ReaderSession);
                                    if (q == XP_UI_READER_BASE_QUERY_SUBSCRIBER_EXIT)
                                      return pluginevents::anySubscriber(pluginevents::Event::ReaderExit);
                                    return value;
                                  },
                                  [](void* p, uint8_t c, int32_t a, int32_t b, void* data) -> uint32_t {
                                    auto& v = *static_cast<Visit*>(p);
                                    if (c == XP_UI_READER_BASE_COMMAND_BACK) {
                                      if (v.owner.handleBackNavigation()) return 1;
                                      auto* out = static_cast<XpUiReaderTurnInput*>(data);
                                      auto t = ReaderUtils::detectTouchPageTurn(v.owner.renderer, v.owner.mappedInput);
                                      auto [prev, next, tilt] = ReaderUtils::detectPageTurn(v.owner.mappedInput);
                                      out[0] = {static_cast<uint32_t>(t.heldMs), t.prev, t.next, 0, 0};
                                      out[1] = {0, prev, next, tilt, 0};
                                      return 0;
                                    }
                                    auto result = v.native.command(v.native.context, c, a, b, data);
                                    if (c == XP_UI_READER_BASE_COMMAND_EMIT_OPEN ||
                                        c == XP_UI_READER_BASE_COMMAND_EMIT_SESSION ||
                                        c == XP_UI_READER_BASE_COMMAND_EMIT_EXIT)
                                      observeEvent(c, *static_cast<XpXtcEvent*>(data));
                                    return result;
                                  }};
  return xp_ui_reader_base_run(&services, op, a, b);
}
