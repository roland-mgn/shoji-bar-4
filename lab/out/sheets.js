// In the page: sheets of sliders at both ends, with numbers for text and edges.
window.sheets = async function (which, mode) {
  const L=window.playerLab, p=new L.Painter(document.createElement('canvas')), gl=p.gl, W=392,H=170;
  const lin=v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4, base=b=>[11,14,20].map(v=>v/255*.52+b*.48), px=new Uint8Array(W*H*4);
  const cell=(s,c,t,beat,bg)=>{p.begin(W,H);gl.clearColor(...base(bg),1);gl.clear(gl.COLOR_BUFFER_BIT);p.draw(s.kind,L.still(s,c,t,beat).slice(),{x:0,y:0,w:W,h:H},1,0,1);gl.readPixels(0,0,W,H,gl.RGBA,gl.UNSIGNED_BYTE,px)};
  const at=(x,y)=>((H-1-y)*W+x)*4;
  const measure=()=>{let most=0,steep=0;for(let y=14;y<118;y+=4)for(let x=(y<84?90:12);x<384;x+=4){const i=at(x,y);most=Math.max(most,.2126*lin(px[i]/255)+.7152*lin(px[i+1]/255)+.0722*lin(px[i+2]/255))}
    for(let y=4;y<164;y+=2)for(let x=4;x<384;x+=2)for(const [dx,dy] of [[4,0],[0,4]]){const a=at(x,y),b=at(x+dx,y+dy);for(let k=0;k<3;k++)steep=Math.max(steep,Math.abs(px[a+k]-px[b+k]))}return [1.05/(most+.05),steep]};
  const cw=236,ch=103,cols=6,report={};
  const make=async(name,cells)=>{const sheet=document.createElement('canvas');sheet.width=cols*(cw+8);sheet.height=Math.ceil(cells.length/cols)*(ch+24);const g=sheet.getContext('2d');g.fillStyle='#222';g.fillRect(0,0,sheet.width,sheet.height);g.font='13px sans-serif';
    cells.forEach(([label,s,c,t,b],i)=>{const x=(i%cols)*(cw+8)+4,y=Math.floor(i/cols)*(ch+24)+18;cell(s,c,t,b,.12);g.drawImage(p.canvas,x,y,cw,ch);g.fillStyle='#fff';g.fillText(label,x,y-5)});
    const blob=await new Promise(r=>sheet.toBlob(r,'image/png'));await fetch('/'+name+'.png',{method:'POST',body:blob})};
  if(mode==='moments'){for(const c of [0,1,4]){const cells=[];for(const t of [12,150,333,512,777])for(const pr of L.presets)cells.push([pr.name+' at '+t,pr.s,L.covers[c],t,.6]);await make('moments-'+c,cells)}}
  for(const pr of L.presets){if(which&&!which.includes(pr.name))continue;const rows=[['as it is',pr.s]];for(const f of L.fields){const r=L.range(pr.s.kind,f);for(const v of r)rows.push([f[1]+' '+f[5](v),L.put(pr.s,f[0],v)])}
    const bad=[];let least=99;rows.forEach(([label,s],i)=>{let worst=99,steep=0;for(const c of L.covers)for(const t of [61,417,733]){cell(s,c,t,1,.62);const [k,st]=measure();worst=Math.min(worst,k);steep=Math.max(steep,st)}least=Math.min(least,worst);if(i===0||worst<4.5||steep>16)bad.push(`${label}: contrast ${worst.toFixed(1)}, step ${steep}`)});
    report[pr.name]=[...bad,'least contrast '+least.toFixed(1)];if(mode!=='moments')await make('sheet-'+pr.name.replace(/ /g,''),rows.map(([l,s])=>[l,s,L.covers[0],61,.8]))}
  return report;
};
