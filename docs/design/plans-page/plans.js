// PROTOTYPE - plans and favourites. Throwaway.
const ic={plus:'<path d="M8 3.5v9M3.5 8h9"/>',overview:'<path d="M2.5 4h11M2.5 8h11M2.5 12h6.5"/>',tree:'<circle cx="4" cy="4" r="1.6"/><circle cx="12" cy="7.5" r="1.6"/><circle cx="12" cy="12.5" r="1.6"/><path d="M4 5.6v5.4a1.5 1.5 0 0 0 1.5 1.5h4.9M4 7.5h6.4"/>',board:'<rect x="2.5" y="3" width="3" height="10" rx=".9"/><rect x="6.5" y="3" width="3" height="6.5" rx=".9"/><rect x="10.5" y="3" width="3" height="8" rx=".9"/>',plan:'<path d="m2.500 4.500 1.200 1.200L6 3.300M2.500 11l1.200 1.200L6 9.800M8.500 4.700h5M8.500 11.200h5"/>',star:'<path d="m8 2.300 1.750 3.600 3.950.550-2.870 2.760.690 3.930L8 11.260l-3.520 1.880.690-3.930L2.300 6.450l3.950-.550z"/>',chevron:'<path d="m6 4 4 4-4 4"/>',close:'<path d="m5 5 6 6M11 5l-6 6"/>',grip:'<path d="M6 4v.01M10 4v.01M6 8v.01M10 8v.01M6 12v.01M10 12v.01"/>',ok:'<path d="m4 8.500 2.800 2.700L12 5.500"/>'};
const I=n=>`<svg class="icon" viewBox="0 0 16 16">${ic[n]}</svg>`;
const mk={working:'<path d="M7 1.5A5.5 5.5 0 1 1 1.500 7"/>',needsYou:'<circle cx="7" cy="7" r="5.5"/><path d="M7 4v3.5M7 9.9v.1"/>',inReview:'<circle cx="3.8" cy="3.3" r="1.6"/><circle cx="3.8" cy="10.7" r="1.6"/><circle cx="10.2" cy="10.7" r="1.6"/><path d="M3.8 4.9v4.2M10.2 9.1V6.3a2 2 0 0 0-2-2H6.8"/>'};
const say={working:'Working',needsYou:'Needs you',inReview:'In review'};
const M=s=>`<span class="mark is-${s}" title="${say[s]}"><svg viewBox="0 0 14 14">${mk[s]}</svg></span>`;
const N={todo:'To do',prog:'In progress',rev:'In review',done:'Done'};
const x=(key,t,kind,src,st,o={})=>({key,t,kind,src,st,...o});
const all=[
 x('PAY-12','Pay in instalments','Capability','Payments','prog',{open:1,tell:'2 new parts',c:[x('SHOP-31','Instalment plans in checkout','Feature','Web shop','prog',{s:'working'}),x('BILL-14','Schedule and charge a plan','Feature','Billing','rev',{s:'inReview'}),x('BILL-15','Refund a part of a plan','Feature','Billing','todo'),x('SHOP-36','Say why a plan was refused','Feature','Web shop','todo'),x('SHOP-29','E-mails before each charge','Feature','Web shop','done')]}),
 x('CAT-7','Search that finds things','Capability','Catalogue','prog',{c:[x('SHOP-40','Search as you type','Feature','Web shop','todo'),x('SHOP-41','Tolerate typos','Feature','Web shop','done'),x('IDX-9','Rank by what sells','Feature','Indexer','prog',{s:'needsYou'})]}),
 x('BILL-22','Invoices in two currencies','Feature','Billing','todo',{tell:'New comment',c:[x('BILL-23','Keep the rate of the day','Story','Billing','todo'),x('BILL-24','Two totals in the PDF','Story','Billing','todo')]}),
 x('#210','Dark theme','Issue','GitHub · web-shop','done'),
 x('SHOP-77','Total is wrong with two coupons','Bug','Web shop','todo',{note:'Support asks about it every day',due:'Today'}),
 x('BILL-31','Rotate the old signing key','Task','Billing','todo',{note:'Before the audit',due:'Mon'}),
 x('#219','Broken link in the footer','Issue','GitHub · web-shop','todo',{old:'Here for 9 days'}),
 x('SHOP-80','Update the card form library','Task','Web shop','todo'),
 x('CAT-11','Photos that load at once','Capability','Catalogue','todo',{c:[x('SHOP-60','Smaller previews','Feature','Web shop','todo')]}),
 x('PAY-19','Gift cards','Capability','Payments','todo',{c:[x('SHOP-90','Buy a gift card','Feature','Web shop','todo'),x('BILL-40','Take a gift card as money','Feature','Billing','todo')]})];
const flat=[];all.forEach(i=>{flat.push(i);(i.c||[]).forEach(c=>{c.up=i;flat.push(c)})});
const at=k=>flat.find(i=>i.key===k);
let L={fav:{t:'Favourites',k:['SHOP-77','BILL-31','#219']},p1:{t:'My MVP',k:['PAY-12','CAT-7','BILL-22','#210'],by:'9 Jan'},p2:{t:'Tech debt',k:['SHOP-80']}};
let S={v:'A',at:'p1',q:'',pick:new Set,menu:false,gone:null};
const E=(a,k='')=>`data-a="${a}" data-k="${k}"`;
const share=i=>[i.c.filter(c=>c.st==='done').length,i.c.length];
const total=l=>l.k.map(at).reduce(([a,b],i)=>i.c?[a+share(i)[0],b+share(i)[1]]:[a+(i.st==='done'),b+1],[0,0]);
const bar=([a,b],w=64)=>`<i style="width:${w}px"><b style="width:${100*a/b}%"></b></i>`;
const bigbar=([a,b],w=180)=>`<span class="bar" style="width:${w}px"><i style="width:${100*a/b}%"></i></span>`;
const fav=k=>L.fav.k.includes(k);
const star=i=>`<button class="star ${fav(i.key)?'y':''}" title="${fav(i.key)?'Out of Favourites':'To Favourites'}" ${E('star',i.key)}>${I('star')}</button>`;
const go=i=>i.st==='done'?'':`<button class="button edged" ${E('start',i.key)}>${i.s?'Open':i.c?'Parts':'Start'}</button>`;
const runs=i=>`<span class="runs">${(i.c||[i]).filter(c=>c.s).map(c=>M(c.s)).join('')}</span>`;
function row(i,list,sub){const isFav=list==='fav',where=`${i.kind} · ${i.src}`;
 return`<li><div class="item" style="padding-left:${sub?34:12}px">${list&&!sub?`<span class="grip" title="Drag to reorder">${I('grip')}</span>`:list?'':`<button class="ck ${S.pick.has(i.key)?'y':''}" style="z-index:1" aria-label="Choose" ${E('pick',i.key)}>${S.pick.has(i.key)?I('ok'):''}</button>`}
 ${i.c&&list?`<button class="button square fold" aria-expanded="${!!i.open}" ${E('fold',i.key)}>${I('chevron')}</button>`:'<span class="fold"></span>'}
 <span class="mono dim key">${i.key}</span><span class="what"><span class="cut">${i.t}</span><small class="cut ${isFav&&i.note?"jot":""}">${isFav&&i.note?i.note:where}</small></span>
 ${isFav?(i.due?`<span class="due">${i.due}</span>`:i.old?`<span class="dim" style="font-size:12.5px">${i.old}</span>`:''):i.tell&&list?`<span class="told">${i.tell}</span>`:''}
 ${runs(i)}${i.c?`<span class="share dim">${bar(share(i),58)}${share(i).join(' of ')}</span>`:`<span class="state ${i.st==='done'?'done':''}">${N[i.st]}</span>`}
 ${star(i)}<span class="act">${go(i)}</span>${list&&!sub?`<button class="button square away" title="Take it out of this list" ${E('away',list+'|'+i.key)}>${I('close')}</button>`:'<span style="width:24px"></span>'}</div>${i.c&&i.open&&list?`<ul>${i.c.map(c=>row(c,list,1)).join('')}</ul>`:''}</li>`}
const rows=(l,k)=>`<ul class="sheet outline">${l.map(i=>row(i,k)).join('')}</ul>`;
const add=(k,ph)=>`<div class="addto">${I('plus')}<input data-add="${k}" placeholder="${ph||'Add an issue: its key, a link or some words'}" value="${S.qk===k?S.q:''}">${S.qk===k&&S.q?`<div class="pop">${flat.filter(i=>!L[k].k.includes(i.key)&&(i.key+' '+i.t).toLowerCase().includes(S.q.toLowerCase())).slice(0,5).map(i=>`<button ${E('put',k+'|'+i.key)}><span class="mono dim">${i.key}</span><span class="cut">${i.t}</span><span class="dim">${i.kind} · ${i.src}</span></button>`).join('')||'<p class="none0">Nothing is found</p>'}</div>`:''}</div>`;
const parted=k=>{const l=L[k].k.map(at);return[l.filter(i=>i.st!=='done'),l.filter(i=>i.st==='done')]};
const body=k=>{const[a,b]=parted(k);return(a.length?rows(a,k):`<div class="sheet none0">Nothing is here yet. Add an issue above, or use the star or the tick anywhere an issue is seen.</div>`)+(b.length?`<div class="lab">Done</div>${rows(b,k)}`:'')};
const sum=k=>{const t=total(L[k]);return`<div class="sum">${bigbar(t)}<span>${t[0]} of ${t[1]} done</span>${L[k].by?`<span>by ${L[k].by}, 17 days left</span>`:'<span>No date</span>'}</div>`};
const menu=k=>k==='fav'?'':`<button class="button">Share as text</button><button class="button">Finish the plan</button>`;
const list=k=>`<div class="top"><h2>${L[k].t}</h2><span class="grow"></span>${menu(k)}</div>${k==='fav'?'':sum(k)}${add(k)}${body(k)}`;
const one=()=>`<div class="top"><h2>My work</h2><span class="grow"></span><button class="button edged" ${E('mk')}>${I('plus')}New plan</button></div>`+Object.keys(L).map(k=>{const t=total(L[k]);return`<div class="sec">${I(k==='fav'?'star':'plan')}<h3>${L[k].t}</h3>${k==='fav'?`<span class="dim">${L[k].k.length}</span>`:`${bigbar(t,110)}<span class="dim">${t.join(' of ')}${L[k].by?` · by ${L[k].by}`:''}</span>`}<span class="grow"></span><button class="button square" title="Add an issue" ${E('ask',k)}>${I('plus')}</button></div>${S.qk===k?add(k):''}${body(k)}`}).join('');
const card=(i,k)=>`<div class="pc"><span class="r"><span class="mono">${i.key}</span><span class="cut" style="flex:1">${i.src}</span>${i.tell?`<span class="told">${i.tell}</span>`:''}${star(i)}</span><strong>${i.t}</strong>${i.note?`<span class="r">${i.note}${i.due?`<span class="grow"></span><span class="due">${i.due}</span>`:''}</span>`:''}${i.c?`<span class="r">${bigbar(share(i),120)}${share(i).join(' of ')}</span>${i.c.filter(c=>c.st!=='done').slice(0,3).map(c=>`<span class="p">${c.s?M(c.s):'<span style="width:14px"></span>'}<span class="cut">${c.t}</span><button class="button edged" ${E('start',c.key)}>${c.s?'Open':'Start'}</button></span>`).join('')}`:i.st==='done'?'':`<span class="r">${i.s?M(i.s)+say[i.s]:N[i.st]}<span class="grow"></span><button class="button edged" style="height:26px" ${E('start',i.key)}>${i.s?'Open':'Start'}</button></span>`}</div>`;
const cols=k=>{const l=L[k].k.map(at),on=i=>i.s||(i.c||[]).some(c=>c.s);return`<div class="top"><h2>${L[k].t}</h2><span class="grow"></span>${menu(k)}</div>${k==='fav'?'':sum(k)}${add(k)}<div class="cols">${[['Not started',l.filter(i=>i.st!=='done'&&!on(i))],['I am on it',l.filter(i=>i.st!=='done'&&on(i))],['Done',l.filter(i=>i.st==='done')]].map(([n,c])=>`<div class="col"><b>${n} <span class="dim">${c.length}</span></b>${c.map(i=>card(i,k)).join('')}</div>`).join('')}</div>`};
const work=()=>`<div class="top"><h2>Work</h2><button class="src" aria-pressed="true">Jira</button><button class="src">GitHub · web-shop</button><span class="grow"></span><input class="find" placeholder="Search"></div>${rows(all,'')}`;
const run=()=>S.at==='work'&&S.pick.size?`<div class="run"><b>${S.pick.size} chosen</b><span class="grow"></span><button class="button" ${E('clear')}>Clear</button><button class="button edged" ${E('bulk','fav')}>${I('star')}To Favourites</button><span style="position:relative"><button class="button filled" ${E('menu')}>${I('plan')}Add to a plan</button>${S.menu?`<div class="pop up">${Object.keys(L).filter(k=>k!=='fav').map(k=>`<button ${E('bulk',k)}>${I('plan')}<span class="cut">${L[k].t}</span></button>`).join('')}<button ${E('bulk','+')}>${I('plus')}<span class="cut">A new plan</span></button></div>`:''}</span></div>`:'';
const why={A:'<b>A. Each plan is a page.</b> Favourites and every plan are rows in the sidebar. A page is one list in your own order that unfolds in place.',B:'<b>B. Everything on one page.</b> One row in the sidebar. Favourites and all plans are one under another, like a to-do app.',C:'<b>C. A plan as cards.</b> The sidebar as in A, but a page is three columns, and a card shows its open parts and what runs at once.'};
function side(){const r=(k,icon,t,n,dot)=>`<button class="row" ${S.at===k?'aria-current="page"':''} ${E('at',k)}>${I(icon)}<span class="cut">${t}</span>${dot?'<span class="new" title="Something changed"></span>':''}${n!==undefined?`<span class="n">${n}</span>`:''}</button>`;
 const tell=l=>l.k.some(k=>at(k).tell);
 const mine=S.v==='B'?r('one','plan','My work',Object.values(L).reduce((n,l)=>n+l.k.length,0),1):'';
 const own=S.v==='B'?'':`<div class="hd"><span class="grow">Plans</span></div>`+r('fav','star','Favourites',L.fav.k.length)+Object.keys(L).filter(k=>k!=='fav').map(k=>r(k,'plan',L[k].t,total(L[k]).join('/'),tell(L[k]))).join('')+`<button class="row dim" ${E('mk')}>${I('plus')}<span class="cut">New plan</span></button>`;
 return`<aside class="sidebar glass"><header><h1>Cowork</h1></header><nav>${r('ov','overview','Overview')}${mine}${r('work','board','Work')}${r('ag','tree','Agents')}${r('nw','plus','New')}${own}<section><h2><span class="swatch" style="background:#5b8def"></span><span class="cut">web-shop</span></h2><ul><li><button class="row">${M('working')}<span class="cut">Instalment plans in checkout</span></button></li></ul></section><section><h2><span class="swatch" style="background:#3fae84"></span><span class="cut">billing-api</span></h2><ul><li><button class="row">${M('inReview')}<span class="cut">Schedule and charge a plan</span></button></li></ul></section></nav></aside>`}
const root=document.getElementById('proto');
function draw(){const pg=S.at==='work'?work():S.at==='one'?one():L[S.at]?(S.v==='C'?cols:list)(S.at):`<div class="none0" style="padding-top:200px">Not part of this prototype</div>`;
 const y=root.querySelector('.body')?.scrollTop||0;
 root.innerHTML=`<div id="sw">${['A','B','C'].map(v=>`<button class="${S.v===v?'y':''}" ${E('v',v)}>${{A:'A. A plan is a page',B:'B. All on one page',C:'C. A plan as cards'}[v]}</button>`).join('')}<span class="grow"></span><button ${E('theme')}>Light / dark</button></div><p id="why">${why[S.v]}</p><div id="zoom"><div id="frame"><div class="shell">${side()}<main class="stage"><div class="body">${pg}</div>${run()}${S.gone?`<div class="notice glass"><span>${S.gone[0]}</span><button class="button" ${E('undo')}>Undo</button></div>`:''}</main></div></div></div>`;
 root.querySelector('.body').scrollTop=y;fit();if(S.qk){const i=root.querySelector(`[data-add="${S.qk}"]`);if(i&&S.focus){i.focus();i.setSelectionRange(99,99)}}}
function fit(){document.getElementById('zoom').firstChild.style.zoom=Math.min(1.25,root.clientWidth/1080)}
const undoable=(w,f)=>{const was=JSON.stringify(L);f();S.gone=[w,was]};
const fresh=()=>{const k='p'+Date.now();L[k]={t:'New plan',k:[]};return k};
root.addEventListener('input',e=>{if(!e.target.dataset.add)return;S.qk=e.target.dataset.add;S.q=e.target.value;S.focus=1;draw()});
root.addEventListener('click',e=>{const b=e.target.closest('[data-a]');if(!b)return;const{a,k}=b.dataset,[p,q]=k.split('|');if(a!=='undo')S.gone=null;
({v:()=>{S={...S,v:k,at:k==='B'?'one':'p1',qk:null,q:'',pick:new Set}},theme:()=>{const h=document.documentElement;h.dataset.theme=h.dataset.theme==='dark'?'light':'dark'},at:()=>{S.at=k;S.qk=null;S.q=''},fold:()=>at(k).open=!at(k).open,
star:()=>fav(k)?undoable('Out of Favourites',()=>L.fav.k=L.fav.k.filter(i=>i!==k)):L.fav.k.push(k),away:()=>undoable(`Out of ${L[p].t}. Nothing changed in the tracker.`,()=>L[p].k=L[p].k.filter(i=>i!==q)),
put:()=>{L[p].k.push(q);S.q='';S.focus=1},ask:()=>{S.qk=S.qk===k?null:k;S.q='';S.focus=1},start:()=>{const i=at(k);if(i.c)i.open=!i.open;else if(!i.s){i.s='working';i.st='prog'}},mk:()=>{const n=fresh();if(S.v!=='B')S.at=n},
pick:()=>S.pick.has(k)?S.pick.delete(k):S.pick.add(k),clear:()=>S.pick.clear(),menu:()=>S.menu=!S.menu,bulk:()=>{const to=k==='+'?fresh():k;undoable(`${S.pick.size} added to ${L[to].t}`,()=>S.pick.forEach(i=>L[to].k.includes(i)||L[to].k.push(i)));S.pick.clear();S.menu=false},undo:()=>{L=JSON.parse(S.gone[1]);S.gone=null}}[a]||(()=>{}))();draw()});
addEventListener('resize',fit);
document.documentElement.dataset.theme=matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light';
draw();
