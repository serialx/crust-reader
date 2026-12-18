#pragma once

#include "xp_epub_session.h"
#include "xp_page_paint.h"

#ifdef __cplusplus
extern "C" {
#endif
typedef struct XpPlanStatus XpPlanStatus;
XpPlanStatus* xp_ui_plan_status(XpUiPlan* plan, const XpEpubStatusFacts* layout, const XpEpubStatus* content,
                                const XpPageTarget* target);
XpPlanStatus* xp_ui_plan_status_with_workspace(XpUiPlan* plan, const XpEpubStatusFacts* layout, XpAppText title,
                                               const XpPageTarget* target, size_t workspace);
void xp_ui_plan_status_commit(XpPlanStatus* status, const XpEpubStatusFacts* sample, uint16_t layoutPercent);
typedef struct XpStatusPreview XpStatusPreview;
XpStatusPreview* xp_ui_status_preview(const XpEpubStatusFacts*, XpAppText, const XpPageTarget*);
void xp_ui_status_preview_commit(XpStatusPreview*, const XpEpubStatusFacts*, uint16_t layoutPercent);
void xp_ui_status_preview_paint(const XpStatusPreview*, const XpGlyphTarget*);
void xp_ui_status_preview_drop(XpStatusPreview*);
#ifdef __cplusplus
}
#endif
