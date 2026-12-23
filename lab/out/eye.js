window.eye = async function (try_) {
  const L=window.playerLab, p=new L.Painter(document.createElement('canvas')), gl=p.gl, W=98,H=43, px=new Uint8Array(W*H*4), lin=v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4, Lab=y=>y>.008856?116*Math.cbrt(y)-16:903.3*y, res=[];
  for(const pr of L.presets){const s=L.resolve({...pr.s,...(pr.name==='Now'?{}:try_||{})});let least=99;const row=[];
    for(const [bn,b] of [['dark',.12],['middle',.35],['bright',.62]]){const base=[11,14,20].map(v=>v/255*.52+b*.48),d=[];
      for(const c of L.covers){let sum=0;for(const t of [61,150,333,512]){const l=[.3,.9].map(beat=>{p.begin(W,H);gl.clearColor(...base,1);gl.clear(gl.COLOR_BUFFER_BIT);p.draw(s.kind,L.still({...s,amount:1},c,t,beat).slice(),{x:0,y:0,w:W,h:H},W/392,0,1);gl.readPixels(0,0,W,H,gl.RGBA,gl.UNSIGNED_BYTE,px);let l=0,m=0;for(let i=0;i<px.length;i+=4){const y=.2126*lin(px[i]/255)+.7152*lin(px[i+1]/255)+.0722*lin(px[i+2]/255);l+=Lab(y);const X=(i/4)%W,Y=H-1-Math.floor(i/4/W);if(X>22&&X<96&&Y>3&&Y<30)m=Math.max(m,y)}least=Math.min(least,1.05/(m+.05));return l/(W*H)});sum+=(l[1]-l[0])/4}d.push((sum>0?'+':'')+sum.toFixed(1))}
      row.push(bn+' '+d.join(' '))}
    res.push(pr.name+' | '+row.join(' | ')+' | text '+least.toFixed(1))}
  return res;
};
