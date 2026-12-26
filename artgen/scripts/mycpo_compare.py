"""Comparison sheet of the mycpo front variants: .venv/bin/python scripts/mycpo_compare.py   (needs work/mycpo_var/{a,b,c}/)"""
from PIL import Image, ImageDraw, ImageFont
import subprocess, io
F=lambda n: ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf',n)
S=Image.new('RGB',(1500,2120),(16,18,28)); d=ImageDraw.Draw(S)
def put(y,lab,get):
    d.text((20,y+8),lab,font=F(24),fill=(230,232,240)); d.text((1040,y+8),'game size, 4 headings',font=F(18),fill=(160,165,180))
    for i,f in enumerate((0,8)): b=get(f).resize((480,480),Image.LANCZOS); S.paste(b,(20+i*480,y+36),b)
    for i,f in enumerate((0,16,32,48)): b=get(f).resize((80,80),Image.LANCZOS); S.paste(b,(1060+i%2*130,y+140+i//2*130),b)
put(0,'Before  (no painted mouth)',lambda f: Image.open(io.BytesIO(subprocess.check_output(['git','show',f'caab1a15:assets/ships_hd/mycpo/r{f:02}.png'],cwd='..'))).convert('RGBA'))
for i,(l,x) in enumerate((('A  short snout, dark opening','a'),('B  same, warm glow in the throat','b'),('C  longer, narrower cone, dark opening','c'))): put(530*(i+1),l,lambda f: Image.open(f'work/mycpo_var/{x}/r{f:02}.png').convert('RGBA'))
S.save('mycpo_front_variants.png')
