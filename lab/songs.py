import json,urllib.request,urllib.parse,sys
ids="mLwtfg57kbs VFiqDEkzabE Mmw-PpWhKFg BpMzDxtInjI xIYfDbkq-SM 7JI8XY1Fvto 65xX7zyr-fA 2S24-y0Ij3Y -QxMzUEJH4Q 6g3xwhh99-c oOo-PFEhXOE mxx_WcjV5U8".split()
with open('songs.txt','w') as f:
    for i in ids:
        u="https://www.youtube.com/oembed?format=json&url="+urllib.parse.quote("https://www.youtube.com/watch?v="+i,safe='')
        try: d=json.load(urllib.request.urlopen(u,timeout=15)); n=d['title']+' - '+d['author_name'].removesuffix(' - Topic')
        except Exception as e: n=i; print(i,e)
        f.write(i+'\t'+n.replace('\t',' ')+'\n')
