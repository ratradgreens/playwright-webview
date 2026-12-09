// Frame agent for webviews whose API only runs scripts in the top frame (WebKitGTK, Android). Installed in the
// bridge's isolated world of every frame at document start. Each parent gives its child frames stable
// keys ("m" is the top frame, "m.1", "m.1.2"...), kept across the child's navigations; calls travel
// down from the top frame with postMessage, carrying a token page scripts cannot read, and results go
// straight to the host through the host channel below.
// Placeholders filled in by frames.rs: the token (a random string) and the boot code (the bridge
// shim and in-page script, run on a frame's first call).
(()=>{const G=globalThis;if(G.__pwwvFrame)return;
const T=__TOKEN__,TOP=window===window.top,RUN='pwwv-run-'+T,RET='pwwv-ret-'+T;
// The host channel: WebKit's pwwvframe message handler, or the DevTools binding __pwwvFrameUp (Chromium).
const H=()=>G.webkit&&webkit.messageHandlers&&webkit.messageHandlers.pwwvframe||typeof G.__pwwvFrameUp==='function'&&{postMessage:s=>G.__pwwvFrameUp(s)};
const up=m=>{try{const h=H();h&&h.postMessage(JSON.stringify(m))}catch(e){}};
const st={key:TOP?'m':null,parent:null,seq:0,kids:new Map(),keys:new WeakMap(),wait:[],iso:0};
Object.defineProperty(G,'__pwwvFrame',{value:st});
const post=(w,m)=>{try{w.postMessage(Object.assign({__pwwv:T},m),'*')}catch(e){}};
const elFor=w=>{for(const f of document.querySelectorAll('iframe,frame')){try{if(f.contentWindow===w)return f}catch(e){}}return null};
const name=()=>{try{return String(window.name||'')}catch(e){return ''}};
const info=s=>({t:'frame',key:st.key,parent:st.parent,url:location.href,name:name(),state:s});
const hello=w=>{const el=elFor(w);let k=el&&st.keys.get(el);if(!k){k=st.key+'.'+(++st.seq);if(el)st.keys.set(el,k)}
st.kids.set(k,{w,el});post(w,{t:'ack',key:k,parent:st.key})};
const ready=()=>{up(info('attached'));const rs=document.readyState;if(rs!=='loading')up(info('dcl'));if(rs==='complete')up(info('load'));
for(const w of st.wait.splice(0))hello(w)};
const done=(cid,r)=>up(Object.assign({t:'result',cid},r));
const route=d=>{if(d.to===st.key)return void exec(d);
for(const[k,c]of st.kids)if(d.to===k||d.to.startsWith(k+'.'))return post(c.w,d);
done(d.cid,{gone:1})};
st.route=route;
const boot=()=>{__BOOT__};
const iso=async(body,args)=>{const f=(0,eval)('(async(__pwwvArgs)=>{'+body+'\n})');const v=await f(args);return{ok:v==null?'null':String(v)}};
const pend=new Map();let mseq=0;
document.addEventListener(RET,e=>{let d;try{d=JSON.parse(e.detail)}catch(x){return}e.stopImmediatePropagation();const p=pend.get(d.id);if(!p)return;
if(d.ack){p.ack=1;return}pend.delete(d.id);p.res(d)},true);
// Runs a function body in this frame's main world through the main-world hook; where the frame's
// Content-Security-Policy forbids eval there, or the hook is missing, in this isolated world instead.
const main=(body,args)=>{if(st.iso)return iso(body,args);return new Promise(res=>{const id=++mseq,p={ack:0,res:d=>{if(d.csp){st.iso=1;res(iso(body,args))}else res(d)}};
pend.set(id,p);document.dispatchEvent(new CustomEvent(RUN,{detail:JSON.stringify({id,body,args})}));
if(!p.ack){pend.delete(id);res(iso(body,args))}})};
const exec=async d=>{try{
if(d.op==='origin'){const c=st.kids.get(d.child),el=c&&c.el;if(!el||!el.isConnected)return done(d.cid,{ok:'null'});
const r=el.getBoundingClientRect(),cs=getComputedStyle(el);
return done(d.cid,{ok:JSON.stringify({x:r.left+el.clientLeft+(parseFloat(cs.paddingLeft)||0),y:r.top+el.clientTop+(parseFloat(cs.paddingTop)||0)})})}
if(d.op==='call'){if(!G.__pwwvBridge)boot();const r=await G.__pwwvBridge.call(d.m,JSON.parse(d.a));return done(d.cid,{ok:r===undefined?'null':JSON.stringify(r)})}
if(d.op==='main')return done(d.cid,await main(d.body,d.args));
done(d.cid,{err:'unknown frame operation '+d.op})}catch(e){done(d.cid,{err:String(e&&e.message||e)})}};
addEventListener('message',ev=>{const d=ev.data;if(!d||typeof d!=='object'||d.__pwwv!==T)return;ev.stopImmediatePropagation();
if(d.t==='hello'){if(st.key)hello(ev.source);else st.wait.push(ev.source)}
else if(d.t==='ack'){if(ev.source!==window.parent||st.key)return;st.key=d.key;st.parent=d.parent;ready()}
else if(d.t==='call')route(d)},true);
if(!TOP){post(window.parent,{t:'hello'});
document.addEventListener('DOMContentLoaded',()=>{if(st.key)up(info('dcl'))},{once:true});
addEventListener('load',()=>{if(st.key)up(info('load'))},{once:true})}
// A child frame is detached when its element leaves the document.
new MutationObserver(()=>{for(const[k,c]of st.kids)if(c.el&&!c.el.isConnected){st.kids.delete(k);up({t:'detached',key:k})}}).observe(document,{childList:true,subtree:true});
})();
