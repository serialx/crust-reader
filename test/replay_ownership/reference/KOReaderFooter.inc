    case XP_KO_HINTS: {
      const auto hints = mappedInputManager.mapLabels(leaf.labels[0], leaf.labels[1], leaf.labels[2], leaf.labels[3]);
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      if (static_cast<const KOReaderBands*>(view->bands)->saveError) {
        leaf.kind = SleepListLeaf::Kind::Custom;
        leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& l) {
          struct Footer {
            GfxRenderer& renderer;
            const SleepListLeaf& leaf;
          } footer{renderer, l};
          return frame.stamp(
              [](void* raw, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
                auto& f = *static_cast<Footer*>(raw);
                const auto& s = f.leaf.labels;
                GUI.drawButtonHints(f.renderer, s[0], s[1], s[2], s[3]);
                const char* label = tr(STR_ERROR_GENERAL_FAILURE);
                BaseTheme::paintPopup(f.renderer, label, BaseTheme::popupBounds(f.renderer, label));
              },
              &footer, c, clip);
        };
      }
      break;
    }
