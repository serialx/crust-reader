# Transparent sleep on X3

Run `RUSTC_BOOTSTRAP=1 python3 test/png_loan/lookup.py` from the repository
root with the Rust dependencies cached. It compares both first-lookup widths
on the same ordered chunks and checks the result and bytes after each call.

`transparent.json` lists six release cases. The hashes cover the 528 × 792
grayscale bytes in display order. Each case checks the page before Power,
the final screen and the sleep refusal in the log. The target is the published
CrossPoint 2.1.0 screen. Two cases record the current difference explicitly.

| Case | Screen before Power |
|---|---|
| gh | Lyra Home with one recent book |
| gs | Top Settings |
| gr | Second text page with the SD reading font |
| r55 | First page with many distinct glyphs |
| koReader | Second Korean page with the SD reading font |
| koThree | Three Covers Home with three books |

Use Pillow and the same emulator identity as the UI screen tests. Reserve
one emulator slot per run. Use a new output directory and an X3 flash image
that includes the bootloader and partition table.

```sh
python3 test/png_loan/transparent.py gr out/gr --image flash.bin --identity emulator-identity.json
python3 test/png_loan/transparent.py gr out/gr
```

The second command checks a saved run without starting the emulator. Keep
`run/shots/before.png`, `run/shots/sleep.png` and `run/log.txt` together.

For both Korean cases add `--korean inputs` to the first command. Save the
[public text of 운수 좋은 날 by 현진건](https://ko.wikisource.org/wiki/운수_좋은_날)
as `inputs/story.html` (the article HTML with 82 paragraphs). Download
[NanumGothic-Regular.ttf and its OFL license](https://github.com/google/fonts/tree/main/ofl/nanumgothic)
into `inputs`. The TTF SHA-256 is
`76f45ef4a6bcff344c837c95a7dcc26e017e38b5846d5ae0cdcb5b86be2e2d31`.
With freetype-py and fonttools installed, generate the 2,657,758-byte font
outside the repository.

```sh
mkdir -p inputs/Dalbit
python3 lib/EpdFont/scripts/fontconvert_sdcard.py --intervals latin-ext,hangul \
  --size 16 --style regular inputs/NanumGothic-Regular.ttf -o inputs/Dalbit/Dalbit_16.cpfont
```

The generator checks the extracted text and the converted font before
building the card. A changed source needs review before updating the hashes.
