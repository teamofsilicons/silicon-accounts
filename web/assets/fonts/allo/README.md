# Allo for standalone sign-in

The hosted pages use the full Allo variable font. The SDK and the provider error page only need
Latin button text and short instructions. They share a 400–700 weight cut at 14pt with roundness 20.
Ship the accompanying OFL.txt with both files. Use a new filename when updating the font.

To regenerate `signin-v1.woff2`, run this from this directory with FontTools and Brotli installed.

```python
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

font = TTFont("AlloVariable.woff2")
options = subset.Options()
options.hinting = False
options.layout_features = ["kern", "liga"]
cut = subset.Subsetter(options)
cut.populate(unicodes=list(range(32, 127)) + [160, 183] + list(range(0x2010, 0x2028)))
cut.subset(font)
font = instantiateVariableFont(font, {"ROND": 20, "wght": (400, 700), "opsz": 14})
font.flavor = "woff2"
font.save("signin-v1.woff2")
```
