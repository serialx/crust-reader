// Pipe actual renderer requests to the SDK trace harness. The panel image
// itself comes from DisplayTrace's deterministic BW and gray plane patterns.
namespace draw {
int panelScript(int width, int height) {
  panel.profileWidth = width;
  panel.profileHeight = height;
  renderer.begin();
  auto& r = renderer;
  panel.trace = true;
  std::puts("begin\nframe 0");
  r.displayBuffer(HalDisplay::FULL_REFRESH);
  for (int o = 0; o < 4; ++o) {
    r.setOrientation(static_cast<GfxRenderer::Orientation>(o));
    std::puts("frame 1");
    r.displayWindow(-9, -5, 47, 34);
    r.displayWindow(-80, -80, 5, 5);
    r.displayWindow(0, 4, 0, 19);
    // A strip loan must leave the entire previous target and plane intact.
    std::array<uint8_t, 100 * 19> strip{};
    for (auto mode : {GfxRenderer::GRAYSCALE_LSB, GfxRenderer::GRAYSCALE_MSB}) {
      auto* prior = r.getWriteTarget();
      {
        GfxRenderer::PreparedPlane plane(r, strip.data(), 41, 19, mode, true);
        assert(r.getWriteTarget() == strip.data() && r.getWriteOriginY() == 41 && r.getWriteRows() == 19);
        assert(r.getRenderMode() == mode && r.grayPlanesAreAbsolute());
      }
      assert(r.getWriteTarget() == prior && r.getWriteOriginY() == 0 && r.getWriteRows() == height);
      assert(r.getRenderMode() == GfxRenderer::BW && !r.grayPlanesAreAbsolute());
    }
  }
  r.setOrientation(GfxRenderer::Portrait);
  std::puts("frame 1");
  r.displayBufferAsync(HalDisplay::FAST_REFRESH);
  std::puts("poll");
  r.displayWindow(10, 10, 20, 18);
  r.waitRefreshComplete();
  r.promoteNextRefresh(HalDisplay::HALF_REFRESH);
  r.displayWindow(10, 10, 20, 18);
  r.displayWindow(10, 10, 20, 18);
  std::puts("gray-window 0\ngray-window 900\ngray-base 0\ncondition\ngray-strips\ngray-show\ncleanup\nseed");
  std::puts("invert 1\nframe 1");
  r.displayWindow(10, 10, 20, 18);
  r.displayWindow(10, 10, 20, 18);
  std::puts("invert 0\nsleep");
  return 0;
}
}  // namespace draw
