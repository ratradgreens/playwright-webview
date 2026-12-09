// Main-world half of the frame agent (frames.js), in child frames only: runs function bodies the
// isolated world sends with a CustomEvent and answers with another. Replies `ack` at once so the
// isolated world knows the hook exists, and `csp` when the frame's policy forbids eval.
(()=>{if(window===window.top||globalThis.__pwwvFrameMain)return;globalThis.__pwwvFrameMain=1;
const T=__TOKEN__,RUN='pwwv-run-'+T,RET='pwwv-ret-'+T;
const ret=d=>document.dispatchEvent(new CustomEvent(RET,{detail:JSON.stringify(d)}));
document.addEventListener(RUN,e=>{let d;try{d=JSON.parse(e.detail)}catch(x){return}e.stopImmediatePropagation();ret({id:d.id,ack:1});let f;
try{f=(0,eval)('(async(__pwwvArgs)=>{'+d.body+'\n})')}catch(x){const m=String(x&&x.message||x);
return ret({id:d.id,csp:x instanceof EvalError||/unsafe-eval|Content Security|Refused to evaluate/i.test(m)?1:0,err:m})}
Promise.resolve().then(()=>f(d.args)).then(v=>ret({id:d.id,ok:v==null?'null':String(v)}),x=>ret({id:d.id,err:String(x&&x.message||x)}))},true)})();
