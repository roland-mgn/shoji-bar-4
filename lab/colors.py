# The colors of each song's cover, from YouTube's small picture; only 40x40 numbers are used, no picture is kept.
import io,json,urllib.request
from concurrent.futures import ThreadPoolExecutor
from PIL import Image
def one(l):
    i,n=l.rstrip('\n').split('\t'); im=Image.open(io.BytesIO(urllib.request.urlopen(f'https://i.ytimg.com/vi/{i}/hqdefault.jpg',timeout=20).read())).convert('RGBA')
    w,h=im.size; s=int(h*.74); return i,list(im.crop(((w-s)//2,(h-s)//2,(w+s)//2,(h+s)//2)).resize((40,40),Image.LANCZOS).tobytes())
with ThreadPoolExecutor(6) as p: json.dump(dict(p.map(one,open('songs.txt'))),open('/tmp/claude-1000/s/691865177084/scratchpad/px.json','w'))
