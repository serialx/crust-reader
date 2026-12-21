"""Compare the parent popup painters and metrics with the live facts reader and Rust painter."""
from pathlib import Path
import re
import sys

root, out = map(Path, sys.argv[1:])
sys.path.insert(0, str(root / "test"))
from theme_oracle import theme as parent_theme
sys.path.insert(0, str(root / 'test/reader_lifecycle'))
from test_popup_resource import definition, native_leaf
source = parent_theme("BaseTheme.cpp")
header = parent_theme("BaseTheme.h")
fields = re.findall(r'^  (?:int|float|bool) (popup\w+);', header, re.M)
parts = ['struct ThemeMetrics {']
for field in fields:
    parts.append(re.search(r'^  (?:int|float|bool) ' + field + ';', header, re.M).group())
parts.append('};')
for name, file in [('base', 'BaseTheme.h'), ('lyra', 'lyra/LyraTheme.h'),
                   ('rounded', 'roundedraff/RoundedRaffTheme.h')]:
    s = parent_theme(file)
    values = [re.search(r'\.' + f + r'\s*=\s*([^,]+),', s).group(1) for f in fields]
    parts.append('static const ThemeMetrics '+name+'Metrics{'+','.join(values)+'};')
parts += ['struct Rect {int x,y,width,height;};',
          'struct UITheme { ThemeMetrics metrics=baseMetrics; static UITheme& getInstance(){static UITheme t;return t;} const ThemeMetrics& getMetrics() const {return metrics;} };',
          '#define GUI UITheme::getInstance()',
          '''struct BaseTheme {
            static Rect popupBounds(const GfxRenderer&,const char*);
            static void paintPopup(const GfxRenderer&,const char*,const Rect&);
            static Rect paintPopupProgress(const GfxRenderer&,const Rect&,int);
            Rect drawPopup(const GfxRenderer&,const char*)const; void fillPopupProgress(const GfxRenderer&,const Rect&,int)const;};''',
          definition(source, 'Rect BaseTheme::popupBounds('),
          definition(source, 'void BaseTheme::paintPopup('),
          definition(source, 'Rect BaseTheme::paintPopupProgress('),
          definition(source, 'Rect BaseTheme::drawPopup('),
          definition(source, 'void BaseTheme::fillPopupProgress('),
          'static auto readFacts = '+native_leaf((root/'src/activities/RustAppResources.cpp').read_text(),'popup_facts')+';']
out.write_text('\n'.join(parts)+'\n')
