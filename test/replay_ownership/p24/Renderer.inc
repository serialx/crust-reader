  // What the shipping list frame asks of the renderer.
  static constexpr int BW = 0;
  mutable XpUiPlan* plan = nullptr;
  struct RecordScope {
    const GfxRenderer& renderer;
    RecordScope(const GfxRenderer& r, XpUiPlan& next) : renderer(r) { r.plan = &next; }
    ~RecordScope() { renderer.plan = nullptr; }
  };
  bool isSdCardFont(int) const { return false; }
  const GfxRenderer& getFontMap() const { return *this; }
  const XpLoadedFonts* raw() const { return nullptr; }
  void pageTarget(XpPageTarget& out) const { pageTarget(out, false); }
  std::array<int, 4> getClipRect() const { return {}; }
  void setClipRect(int, int, int, int) const {}
  void displayBuffer(int mode = 1) const;
