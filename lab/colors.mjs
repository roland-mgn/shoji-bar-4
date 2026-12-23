import {createRequire} from 'node:module';import {readFileSync as r,writeFileSync as w} from 'node:fs';
const c=createRequire(import.meta.url)('./src/core.js'),px=JSON.parse(r(process.argv[2])),col=v=>Math.max(...v)-Math.min(...v),out={};
for(const [id,p] of Object.entries(px)){const four=c.picks(p);let m=four.reduce((a,b)=>col(b)>=col(a)?b:a);const l=.2126*m[0]+.7152*m[1]+.0722*m[2];if(l<.48){const t=Math.min(.65,Math.max(0,(.62-l)/.62));m=m.map(v=>v+(1-v)*t)}
 const show=[];for(let y=0;y<5;y++)for(let x=0;x<5;x++){const s=[0,0,0];for(let j=0;j<8;j++)for(let i=0;i<8;i++)for(let k=0;k<3;k++)s[k]+=p[((y*8+j)*40+x*8+i)*4+k]/64;show.push(s.map(Math.round))}
 const n=v=>v.map(a=>a.map(b=>+b.toFixed(4)));out[id]={colors:n(four.map(q=>c.darkened(q).map(c.byte))),grid:n(c.coverGrid(p,40,40)),accent:`rgb(${m.map(v=>Math.round(v*255)).join(' ')})`,show}}
w('colors.json',JSON.stringify(out));console.log(Object.keys(out).length,'covers');
