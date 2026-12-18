#include <xp_page_paint.h>
static GfxRenderer* currentRenderer;
extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  currentRenderer->pageTarget(*out, false);
  return currentRenderer->getFontCacheManager() != nullptr;
}

struct PaintOwner {
  const char* local;
  const char* status;
  bool published = false;
  const char* text(uint32_t handle) const {
    switch(handle){
      case 3:return status;
      case 4:return "Remote chapter";
      case 5:return "Page 3, 75.00% overall";
      case 6:return "  From: Oracle reader";
      case 7:return local;
      case 8:return "Page 3/10, 25.00% overall";
      default:return nullptr;
    }
  }
};
int main() {
  HalDisplay display;GfxRenderer renderer(display);renderer.begin();
  static EpdFont small(&ubuntu_10_regular),smallBold(&ubuntu_10_bold),body(&ubuntu_12_regular),bodyBold(&ubuntu_12_bold);
  renderer.insertFont(UI_10_FONT_ID,EpdFontFamily(&small,&smallBold));renderer.insertFont(UI_12_FONT_ID,EpdFontFamily(&body,&bodyBold));
  FontDecompressor decompressor;assert(decompressor.init());FontCacheManager cache(renderer.getFontMap(),renderer.getSdCardFonts(),renderer.getTtfFonts());cache.setFontDecompressor(&decompressor);renderer.setFontCacheManager(&cache);
  currentRenderer = &renderer;
  unsigned cases=0;
  for(int orientation=0;orientation<4;++orientation)for(bool touch:{false,true})for(int selection:{0,1,2,3})for(bool bold:{false,true})for(int phase=0;phase<10;++phase)for(int selected:{0,1}){
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));renderer.setClipRect(0,0,renderer.getScreenWidth(),renderer.getScreenHeight());
    KOReaderSyncActivity original(renderer);
    if (phase == XP_KO_RESULT && selected) original.localChapterName = std::string(512, 'A') + " end";
    if (phase == XP_KO_FAILED && selected) original.statusMessage = std::string(256, 'X');
    original.mappedInput.touch=touch;original.theme=ui::themeTokensForLineHeight(renderer.getLineHeight(UI_12_FONT_ID));
    auto& theme=original.theme;theme.bodyText.bold=bold;theme.listSelectionStyle=static_cast<ui::SelectionStyle>(selection);theme.listRowRadius=12;theme.listInset=5;theme.listRowGap=3;
    original.state=static_cast<KOReaderSyncActivity::State>(phase);original.selectedOption=selected;original.render({});const auto expected=display.pixels;
    XpKoLayout layout{};layout.list.screen={0,0,int16_t(renderer.getScreenWidth()),int16_t(renderer.getScreenHeight())};layout.list.area=layout.list.screen;layout.safe=layout.list.screen;
    layout.header={0,10,layout.list.screen.w,38};layout.header_bottom=48;layout.hints_height=48;layout.spacing=8;
    layout.list.font=UI_12_FONT_ID;layout.small_font=UI_10_FONT_ID;layout.fixed_font=UI_10_FONT_ID;
    layout.list.row_height=touch?theme.rowHeight:metrics.listRowHeight;layout.list.row_gap=theme.listRowGap;layout.list.inset=theme.listInset;layout.list.padding=theme.listSidePadding;
    layout.list.radius=theme.listRowRadius;layout.list.selection=selection;layout.list.bold=theme.bodyText.bold;
    layout.space_xs=theme.spaceXs;layout.space_sm=theme.spaceSm;layout.space_md=theme.spaceMd;layout.space_lg=theme.spaceLg;
    layout.body_height=renderer.getLineHeight(UI_12_FONT_ID);layout.small_height=renderer.getLineHeight(UI_10_FONT_ID);layout.fixed_height=layout.small_height;layout.touch=touch;layout.has_device=1;
    XpKoState state{};state.phase=phase;state.selected=selected;
    XpUiCommand commands[32]{};XpUiInteraction hits[2]{};XpUiBuffer buffer{commands,hits,32,2};XpUiScene scene{};
    display.pixels.fill(0x55);
    PaintOwner owner{original.localChapterName.c_str(), original.statusMessage.c_str()};
    XpKoView view{&owner,
      [](void* raw, uint32_t id) { return static_cast<PaintOwner*>(raw)->text(id); },
      [](void* raw, const XpUiScene* output) {
        assert(output->refresh == XP_UI_FAST);
        static_cast<PaintOwner*>(raw)->published = true;
      }, {icon_download_24_bits, icon_upload_24_bits}, nullptr, 0};
    auto refused = buffer;
    refused.command_capacity = 1;
    assert(!xp_ui_koreader_view(&state, &layout, &refused, &scene, &view) && !owner.published);
    assert(xp_ui_koreader_view(&state, &layout, &buffer, &scene, &view) && owner.published);
    if(display.pixels!=expected){unsigned diff=0;for(size_t i=0;i<expected.size();++i)diff+=expected[i]!=display.pixels[i];fprintf(stderr,"KOReader pixels differ orientation=%d touch=%d selection=%d phase=%d option=%d bytes=%u\n",orientation,touch,selection,phase,selected,diff);return 1;}
    ++cases;
  }
  printf("%u KOReader cases match original C++ pixels\n",cases);
}
