import json,urllib.request,sys,time
A="http://127.0.0.1:8188"
CK="Qwen-Rapid-AIO-NSFW-v23.safetensors"
BASE=("Terrifying photorealistic deep-sea leviathan, giant sea monster rising straight up out of the black abyss directly toward the camera, seen from directly above looking down its open mouth, "
"head and gaping jaws centred, symmetrical, {d}, wet glistening scarred skin, creature-feature film quality, extreme detail, dim cold blue-green light from above, body fading into total darkness below, isolated on a pure black background, whole head inside the frame with black margin all around, no text, no people, no ships")
D={
"angler":"a colossal anglerfish and viperfish hybrid with hundreds of long needle-like translucent curved fangs, small dead milky eyes, torn gill flaps, faint bioluminescent veins",
"eel":"a colossal moray eel and dragonfish hybrid with two hinged jaws open wide, rows of jagged glassy fangs, a second inner pharyngeal jaw in the throat, pale glowing amber slit eyes on the sides of the head",
"shark":"a colossal ancient armoured fish like a dunkleosteus crossed with a goblin shark, protruding jaws with ragged bone blades and layered rows of teeth, cratered barnacled hide, small burning amber eyes",
"maw":"a colossal lamprey-kraken with a cavernous vertical mouth of concentric rows of hooked teeth receding down a fleshy red throat, thick barbed tentacles curling around the head, several glaring amber eyes"}
def wf(p,s,n):
    return {"1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":CK}},
"2":{"class_type":"TextEncodeQwenImageEditPlus","inputs":{"clip":["1",1],"vae":["1",2],"prompt":p}},
"3":{"class_type":"TextEncodeQwenImageEditPlus","inputs":{"clip":["1",1],"vae":["1",2],"prompt":""}},
"4":{"class_type":"EmptyLatentImage","inputs":{"width":1024,"height":1024,"batch_size":1}},
"5":{"class_type":"KSampler","inputs":{"model":["1",0],"positive":["2",0],"negative":["3",0],"latent_image":["4",0],"seed":s,"steps":6,"cfg":1.0,"sampler_name":"euler","scheduler":"simple","denoise":1.0}},
"6":{"class_type":"VAEDecode","inputs":{"samples":["5",0],"vae":["1",2]}},
"7":{"class_type":"SaveImage","inputs":{"images":["6",0],"filename_prefix":n}}}
def post(w):
    return json.load(urllib.request.urlopen(urllib.request.Request(A+"/prompt",json.dumps({"prompt":w}).encode(),{"Content-Type":"application/json"})))["prompt_id"]
jobs=[(f"{k}_{s}",post(wf(BASE.format(d=d),s,"lev_"+k))) for k,d in D.items() for s in (1,2)]
from PIL import Image
import io
W=Image.new("RGB",(4*512,2*512))
for i,(n,pid) in enumerate(jobs):
    while True:
        h=json.load(urllib.request.urlopen(A+"/history/"+pid))
        if pid in h: break
        time.sleep(1)
    o=h[pid]["outputs"].get("7")
    if not o: print(n,h[pid]["status"]);continue
    f=o["images"][0]
    im=Image.open(io.BytesIO(urllib.request.urlopen(f"{A}/view?filename={f['filename']}&type=output&subfolder={f['subfolder']}").read()));im.save(n+".png")
    W.paste(im.resize((512,512)),(i//2*512,i%2*512))
W.save("designs1.png")
