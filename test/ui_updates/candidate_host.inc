#include <xp_ui_updates.h>
#include <xp_app.h>
#include <functional>
#include <xp_firmware_update.h>
// The effects fixture scripts complete transfers. The OTA and web job
// oracles separately run the real engines with the same UI transitions.
struct FixtureUpdater : OtaUpdater {
 static void destroy(void*) {}
 void prepareCheck(void*,XpReleaseCheck*) { checkForUpdate(); }
 void prepareInstall(void*,XpReleaseInstall*,void (*cb)(void*),void* ctx) { installUpdate(cb,ctx); }
};
namespace firmware_flash {
 static void destroy(void*) {}
 static void prepareValidation(void*,XpImageValidation*,const char* path,size_t limit) { validateImageFile(path,limit); }
 static void prepareWrite(void*,XpImageWrite*,const char* path,void (*cb)(size_t,size_t,void*),void* ctx) {
   flashFromSdPath(path,cb,ctx);
 }
}
struct UpdateUiActivity:Activity {
 std::function<void(const ActivityResult&)> resultHandler;
 XpAppEventResult xp_app_event(const XpAppEvent* event) {
   assert(event->kind == XP_APP_PICK_FIRMWARE && resultHandler);
   record("push FileBrowser");
   return XP_APP_ACCEPTED;
 }
 bool rustSceneRejected() const { return false; }
 XpUiUpdateState model{},painting{};XpUiUpdateFeedback feedback{};
 struct ModelLock { explicit ModelLock(UpdateUiActivity&){} };
 UpdateUiActivity(const char*n,GfxRenderer&r,MappedInputManager&i,XpUiUpdateKind k,bool recovery=false):Activity(n,r,i){xp_ui_updates_init(&model,k,recovery);}
 uint8_t phase()const{return model.phase;}
 int selectedIndex()const{return model.list.selected;}
 int paintedSelectedIndex()const{return feedback.list.selected;}
 int groupIndex()const{return model.groups.selected;}
 void notify(XpUiUpdateEvent e,uint32_t a=0,uint32_t b=0){xp_ui_updates_notify(&model,e,a,b);}
 uint8_t serviceResult(XpUiUpdateEvent e,uint32_t a=0,uint32_t b=0){return xp_ui_updates_result(&model,e,a,b,nullptr);}
 uint32_t firmwareResult(XpUiUpdateEvent e,uint32_t a,uint32_t b,XpUiFirmware& f){
   serviceResult(e,a,b);
   if(f.check){f.check(f.activity,nullptr,nullptr);return cfg.otaCheck;}
   if(f.install){f.install(f.activity,nullptr,nullptr);return cfg.otaInstall;}
   if(f.validate)return f.validate(f.activity,nullptr,nullptr)?uint32_t(cfg.validate):UINT32_MAX;
   assert(f.write);
   f.write(f.activity,nullptr,nullptr);return cfg.flash;
 }
 struct ResourceLock {ResourceLock(UpdateUiActivity&){} ~ResourceLock(){}};
 virtual int paintedRowCount()const{return 0;}
 virtual void releaseText(){}
 bool preventAutoSleep()override{return xp_ui_updates_sleep(&model);}
 bool skipLoopDelay()override{return xp_ui_updates_delay(&model);}
 void closeRouting(){}
 virtual int rowCount()const{return 0;}virtual int familyCount()const{return 0;}
 virtual void prepareRows(){}virtual bool row(uint16_t,XpUiSettingsRow&)const{return false;}
 virtual void prepareText(){}virtual const char*dynamicText(uint32_t)const{return "";}
 virtual void afterHeader()const{}virtual const char*headerSubtitle()const{return nullptr;}
 virtual const char*fontConfirmLabel()const{return "";}
 virtual void performAction(XpUiUpdateAction,int32_t)=0;
 void loop()override{
   XpUiInput input{};input.pressed=mappedInput.pressed;input.released=mappedInput.released;input.held=mappedInput.held;
   if(mappedInput.tap)input.touch_flags=XP_UI_TOUCH_RELEASED;
   auto e=xp_ui_updates_input(&model,&input,&feedback,0,rowCount(),familyCount());
   if(e.repaint==2)requestUpdate(e.immediate);
   if(e.action)performAction(XpUiUpdateAction(e.action),e.value);
   if(e.repaint==1)requestUpdate(e.immediate);
 }
 uint8_t buildFrame(uint32_t* firstText = nullptr){
   painting=model;
   XpUiCommand commands[128]{};XpUiBuffer buffer{commands,nullptr,128,0};XpUiScene scene{};
   XpUiUpdateLayout layout{};layout.list.list.screen={0,0,528,792};layout.list.list.area=layout.list.list.screen;
   layout.list.list.font=10;layout.list.help_font=10;layout.list.header_height=36;layout.list.top_padding=12;layout.list.side_padding=16;layout.list.spacing=8;
   layout.progress_height=24;layout.popup_padding=16;layout.popup_gap=8;layout.popup_side_margin=20;layout.selection_padding=8;
   XpUiUpdateResources resources{};
   resources.rows.width=[](void*,const char*t,int32_t,uint8_t)->int32_t{return strlen(t)*10;};
   resources.rows.line=[](void*,int32_t)->int32_t{return 24;};
   resources.text=[](void*,uint32_t)->const char*{return "text";};
   resources.text_height=[](void*,uint32_t,int32_t,int16_t,uint8_t,uint8_t)->int16_t{return 24;};
   if(model.kind==XP_UI_UPDATE_FONTS&&(model.phase==2||model.phase==3))return XP_UI_FAST;
   assert(xp_ui_updates_view(&painting,&layout,&resources,&buffer,&feedback,&scene)==1);
   if (firstText) {
     for (unsigned i = 0; i < scene.command_count; ++i) {
       if (commands[i].kind == XP_UI_TEXT_HANDLE) {
         *firstText = commands[i].resource;
         break;
       }
     }
   }
   xp_ui_updates_publish(&model,&painting,&feedback);
   return scene.refresh;
 }
 void render(RenderLock&&)override{
   if(buildFrame())renderer.displayBuffer();
 }
};
