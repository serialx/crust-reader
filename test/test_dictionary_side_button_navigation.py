"""Exercise production dictionary page navigation against the J5D button mapping.

Run: python3 test/test_dictionary_side_button_navigation.py (requires C++20 and Cargo).
"""

from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
mapped_input_source = (ROOT / "test/runtime_input/parent/MappedInputManager.cpp").read_text()
mapping = mapped_input_source[
    mapped_input_source.index("bool MappedInputManager::isNavDirectionSwapped()"):
    mapped_input_source.index("namespace {", mapped_input_source.index("bool MappedInputManager::mapButton("))
]
gpio_stub = r"""
#pragma once
#include <cstdint>
unsigned long millis();
struct XpHalInputPoll;
struct HalGPIO {
  enum { BTN_BACK, BTN_CONFIRM, BTN_LEFT, BTN_RIGHT, BTN_UP, BTN_DOWN, BTN_POWER };
  int pressed = -1;
  bool touch = false;
  bool pressEdge = false;
  bool releaseEdge = false;
  bool held = false;
  uint32_t heldMs = 0;
  bool hasTouch() const { return touch; }
  bool wasPressed(uint8_t button) const { return pressEdge && pressed == button; }
  bool wasReleased(uint8_t button) const { return releaseEdge && pressed == button; }
  bool isPressed(uint8_t button) const { return held && pressed == button; }
  bool isPowerButtonPhysicallyPressed() const { return isPressed(BTN_POWER); }
};
"""

harness = r"""
#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstdint>
#include <initializer_list>
#include "MappedInputManager.h"
#include <cstdio>

class GfxRenderer {
 public:
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  Orientation orientation = Portrait;
  Orientation getOrientation() const { return orientation; }
};

struct CrossPointSettings {
  enum { PREV_NEXT, NEXT_PREV, SIDE_BUTTONS_DISABLED, NEXT_NEXT, PREV_PREV };
  uint8_t sideButtonLayout = PREV_NEXT;
  uint8_t frontButtonBack = HalGPIO::BTN_BACK, frontButtonConfirm = HalGPIO::BTN_CONFIRM;
  uint8_t frontButtonLeft = HalGPIO::BTN_LEFT, frontButtonRight = HalGPIO::BTN_RIGHT;
  uint8_t frontButtonFollowOrientation = 0, sideButtonFollowOrientation = 0;
} SETTINGS;

static unsigned long clockMs = 1000;
unsigned long millis() { return clockMs; }

""" + mapping + r"""
bool MappedInputManager::wasPressed(Button button) const { return mapButton(button, &HalGPIO::wasPressed); }
bool MappedInputManager::wasReleased(Button button) const { return mapButton(button, &HalGPIO::wasReleased); }
bool MappedInputManager::isPressed(Button button) const { return mapButton(button, &HalGPIO::isPressed); }
unsigned long MappedInputManager::getHeldTime() const { return gpio.heldMs; }

int main() {
  HalGPIO gpio;
  GfxRenderer renderer;
  MappedInputManager input(gpio, renderer);

  constexpr bool sideSwaps[2][4] = {
      {false, false, true, false},
      {false, true, true, true},
  };
  int checks = 0;
  for (bool touch : {false, true}) {
    gpio.touch = touch;
    for (bool frontFollow : {false, true}) {
      SETTINGS.frontButtonFollowOrientation = frontFollow;
      for (uint8_t sideFollow : {0, 1}) {
        SETTINGS.sideButtonFollowOrientation = sideFollow;
        for (int orientation = 0; orientation < 4; ++orientation) {
          renderer.orientation = static_cast<GfxRenderer::Orientation>(orientation);
          const bool swapSide = sideSwaps[sideFollow][orientation];
          const bool swapFront = (touch || frontFollow) &&
              (orientation == GfxRenderer::PortraitInverted ||
               orientation == GfxRenderer::LandscapeCounterClockwise);
          for (uint8_t layout = 0; layout < 5; ++layout) {
            SETTINGS.sideButtonLayout = layout;
            for (int physical = 0; physical < 7; ++physical) {
              gpio.pressed = physical;
              const bool up = physical == HalGPIO::BTN_UP;
              const bool down = physical == HalGPIO::BTN_DOWN;
              bool sidePrev = false;
              bool sideNext = false;
              switch (layout) {
                case CrossPointSettings::PREV_NEXT:
                  sidePrev = swapSide ? down : up;
                  sideNext = swapSide ? up : down;
                  break;
                case CrossPointSettings::NEXT_PREV:
                  sidePrev = swapSide ? up : down;
                  sideNext = swapSide ? down : up;
                  break;
                case CrossPointSettings::NEXT_NEXT: sideNext = up || down; break;
                case CrossPointSettings::PREV_PREV: sidePrev = up || down; break;
                default: break;
              }
              const bool next = sideNext || physical == (swapFront ? HalGPIO::BTN_LEFT : HalGPIO::BTN_RIGHT);
              const bool prev = sidePrev || physical == (swapFront ? HalGPIO::BTN_RIGHT : HalGPIO::BTN_LEFT);
              assert(!(next && prev));
              const int delta = static_cast<int>(next) - static_cast<int>(prev);

              gpio.pressEdge = true;
              using B = MappedInputManager::Button;
              std::printf("%d %d %d %d %d %d\n", input.wasPressed(B::Left), input.wasPressed(B::Right),
                          input.wasPressed(B::PageBack), input.wasPressed(B::PageForward),
                          input.isNavDirectionSwapped(), delta);
              ++checks;
            }
          }
        }
      }
    }
  }
  assert(checks == 1120);
}
"""

with tempfile.TemporaryDirectory() as directory:
    tmp = Path(directory)
    (tmp / "HalGPIO.h").write_text(gpio_stub)
    (tmp / "dictionary_buttons.cpp").write_text(harness)
    subprocess.run(
        ["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
         "-I" + directory, "-I" + str(ROOT / "test/runtime_input/parent"), "-I" + str(ROOT / "src"),
         str(tmp / "dictionary_buttons.cpp"),
         "-o", str(tmp / "dictionary_buttons")],
        check=True,
    )
    vectors = subprocess.check_output([str(tmp / "dictionary_buttons")])
    (tmp / "Cargo.toml").write_text(f"""
[package]
name = "dictionary-buttons"
version = "0.1.0"
edition = "2021"
[dependencies]
xp-ui = {{path = "{ROOT / 'rust/crates/xp-ui'}"}}
""")
    (tmp / "src").mkdir()
    (tmp / "src/main.rs").write_text(r"""
use xp_ui::{dictionary::definition::{page_input, State}, model::{self, Input}};
fn main() {
    for line in std::io::stdin().lines() {
        let v: Vec<i32> = line.unwrap().split_whitespace().map(|s| s.parse().unwrap()).collect();
        let buttons = [model::LEFT, model::RIGHT, model::PAGE_BACK, model::PAGE_FORWARD];
        let mask = buttons.into_iter().zip(&v).filter(|(_, v)| **v != 0).fold(0, |m,(b,_)| m|b);
        let delta = v[5];
        let mut state = State {page:5, pages:12, ..Default::default()};
        for (now, expected, changed) in [(1000,1,true),(2000,2,true),(2200,2,false),
                                          (2600,3,true),(2700,3,false),(3000,0,false)] {
            let edge = if delta > 0 {11} else {0};
            if now == 3000 { state.page = edge; }
            let press = now == 1000 || now == 3000;
            let mut input = Input {
                now_ms:now, held_ms:if press {0} else {601},
                pressed:if press {mask} else {0},
                held:if now != 2700 {mask} else {0},
                released:if now == 2700 {mask} else {0},
                ..Default::default()
            };
            let turn = page_input(&mut input,Default::default(),false,528,v[4]!=0);
            let effect = state.update_page(input,turn,false,false,false);
            assert_eq!(state.page, if now == 3000 {edge} else {5 + expected * delta});
            assert_eq!(effect.invalidate != 0, changed && delta != 0);
            assert_eq!(effect.value != 0, changed && delta != 0);
        }
    }
}
""")
    subprocess.run(["cargo", "run", "--quiet", "--manifest-path", str(tmp / "Cargo.toml")],
                   input=vectors, check=True)

print("Passed: 1,120 dictionary mapping combinations, press/hold/release, and page boundaries")
