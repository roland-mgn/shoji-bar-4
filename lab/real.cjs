// How the pulse does on the real songs. There are no known beats, so it is compared with the
// beginnings of drums and notes found with the whole song at hand, on another scale (decibels).
const fs=require('fs'),d=__dirname+'/';Object.assign(globalThis,require(d+'src/core.js'));const {Song}=require(d+'src/music.js'),{Pulse}=require(d+'src/pulse.js');
const base={share:[1,.5,.3,0],attack:16,release:3.6,quiet:.08,ahead:0},H=60;
const avg=a=>a.reduce((x,y)=>x+y,0)/Math.max(1,a.length);
for(const f of fs.readdirSync(d+'songs').filter(f=>f.startsWith('s_'))){
  const o=JSON.parse(fs.readFileSync(d+'songs/'+f)),r=new Song(o).raw,n=r.length/4;
  let top=0;for(const v of r)top=Math.max(top,v);
  const db=(i,b)=>Math.max(-45,20*Math.log10(Math.max(1e-9,r[i*4+b])/top)),on=new Float64Array(n);
  for(let i=2;i<n;i++)for(const [b,w] of [[0,1],[1,.5],[2,.3]])on[i]+=w*Math.max(0,db(i,b)-Math.max(db(i-1,b),db(i-2,b)));
  // Clear beginnings: highest within 0.12 s, well over what is around.
  const at=[];for(let i=20;i<n-20;i++){let hi=true,m=0;for(let j=-60;j<=60;j++)m+=on[Math.min(n-1,Math.max(0,i+j))]/121;for(let j=-7;j<=7;j++)if(on[i+j]>on[i])hi=false;if(hi&&on[i]>2.2*m+2)at.push(i)}
  const line=[];
  for(const [name,s,fps] of [['now',{...base,attack:12,share:[1,0,0,0],follow:'level'},30],['hits',{...base,follow:'hits'},60],['tempo',{...base,follow:'tempo'},60]]){
    const P=new Pulse(),v=new Float64Array(n);let sure=0,bpm=[],jump=0;
    for(let i=0;i<n;i++){P.hear(Array.from(r.subarray(i*4,i*4+4)),s);if(fps===60||i%2)v[i]=P.show(1/fps,s)[0];else v[i]=v[i-1]||0;if(name==='tempo'){sure+=P.k/n;if(i%60===0&&P.period)bpm.push(60/P.period)}if(i>180)jump=Math.max(jump,Math.abs(v[i]-v[i-1])*fps/60)}
    const up=v.map((x,i)=>i?Math.max(0,x-v[i-1]):0),all=up.reduce((a,b)=>a+b,0);
    // When, after a beginning, the light rises most; how much of all rising is near one; and what chance would give.
    let best=0,lag=0;for(let L=-15;L<=20;L++){let q=0;for(const i of at)q+=up[i+L]||0;if(q>best){best=q;lag=L}}
    const near=new Uint8Array(n);for(const i of at)for(let L=-4;L<=9;L++)if(i+L<n&&i+L>=0)near[i+L]=1;
    const part=up.reduce((a,x,i)=>a+(near[i]?x:0),0)/all,luck=near.reduce((a,b)=>a+b,0)/n;
    const peak=[];for(let i=1;i<n-1;i++)if(v[i]>v[i-1]&&v[i]>=v[i+1]&&v[i]>.4)peak.push(v[i]);
    line.push(`${name}: rises ${(lag*1000/H).toFixed(0)} ms after, ${(100*part).toFixed(0)}% on beginnings (luck ${(100*luck).toFixed(0)}%), size ${Math.sqrt(avg([...v].map(x=>x*x))-avg([...v])**2).toFixed(2)}, step ${jump.toFixed(2)}`);
    if(name==='tempo'){const b=[...bpm].sort((x,y)=>x-y),m=b[b.length>>1];line.push(`       leads ${(100*sure).toFixed(0)}% of the time, ${m?.toFixed(1)} beats a minute, steady ${(100*bpm.filter(x=>Math.abs(x/m-1)<.03).length/bpm.length).toFixed(0)}%`)}
  }
  console.log(`${o.name.slice(0,40)}  ${(n/60).toFixed(0)} s, ${(at.length/n*60).toFixed(1)} beginnings a second\n   `+line.join('\n   '));
}
