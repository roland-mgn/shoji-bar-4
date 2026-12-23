window.runs = async function () {
  const L=window.playerLab, p=new L.Painter(document.createElement('canvas')), gl=p.gl, W=98,H=43, px=new Uint8Array(W*H*4), lin=v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4, LIN=Float64Array.from({length:256},(_,i)=>lin(i/255));
  const base=[11,14,20].map(v=>v/255*.52+.62*.48), out=[];
  const draw=(s,par)=>{p.begin(W,H);gl.clearColor(...base,1);gl.clear(gl.COLOR_BUFFER_BIT);p.draw(s.kind,L.pack(par),{x:0,y:0,w:W,h:H},W/392,0,1);gl.readPixels(0,0,W,H,gl.RGBA,gl.UNSIGNED_BYTE,px);let l=0;for(let i=0;i<px.length;i+=4)l+=.2126*LIN[px[i]]+.7152*LIN[px[i+1]]+.0722*LIN[px[i+2]];return l/(W*H)};
  for(const pr of L.presets)for(const ti of [0,1,2,3]){const t=L.tracks[ti].ready(),s=L.timed(pr.s,0),c=L.covers[4],drive=new L.Drive(47,c),pulse=new L.Pulse(),lum=[],T=[];
    for(let i=0;i<60*22;i++){pulse.hear(t.at(i),s);if(drive.step(1/60,null,true,c,s,d=>pulse.show(d,s))&&i>600){lum.push(draw(pr.s,drive.params(L.resolve(pr.s))));T.push(i/60)}}
    // a flash is a pair of opposite changes of 0.1 or more in brightness from 0 to 1
    let flashes=0,ref=lum[0],dir=0,turns=0;for(const v of lum){if(v-ref>.1&&dir<=0){dir=1;turns++;ref=v}else if(ref-v>.1&&dir>=0){dir=-1;turns++;ref=v}else if(dir>0?v>ref:v<ref)ref=v}
    let step=0;for(let i=1;i<lum.length;i++)step=Math.max(step,Math.abs(lum[i]-lum[i-1]));
    const per=60/L.tracks[ti].r.bpm;let up=[];for(let b=Math.ceil(T[0]/per);(b+1)*per<T.at(-1);b++){const w=lum.filter((_,i)=>T[i]>=b*per-.1&&T[i]<(b+1)*per-.1);up.push((Math.max(...w)-Math.min(...w))/(w.reduce((a,b)=>a+b)/w.length))}
    // paused
    let before=null,moved=0,settled=0;pulse.quiet();for(let i=0;i<60*8;i++){const due=drive.step(1/60,null,false,c,s,d=>pulse.show(d,s));if(due)settled=i/60;const now=JSON.stringify(drive.params(pr.s));if(i>60*2.5&&before!==now&&before)moved++;before=now}
    out.push([pr.name,L.tracks[ti].name,'brighter by '+(100*up.reduce((a,b)=>a+b)/up.length).toFixed(0)+'%','largest jump '+(step*100).toFixed(1)+'%','flashes '+(turns/2),'still after '+settled.toFixed(1)+' s, then moved '+moved].join(' | '))}
  return out;
};
