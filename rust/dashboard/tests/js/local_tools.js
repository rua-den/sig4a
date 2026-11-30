const check=(ok,msg)=>{if(!ok)throw Error(msg)};
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
try{
 const readinessRefresh=await window.pywebview.api.startup_readiness(true);
 const readinessCached=await window.pywebview.api.startup_readiness(false);
 for(const readiness of [readinessRefresh,readinessCached]){
  const audio=readiness?.audio||{};
  check(Number.isInteger(audio.device_count)&&audio.device_count>=0,'startup readiness returned an invalid device count');
  check(!Object.prototype.hasOwnProperty.call(audio,'devices'),'startup readiness leaked device IDs');
  check(audio.code==='backend_missing',`missing helper was not reported clearly: ${audio.code}`);
  check(readiness.english_model==='missing'&&typeof readiness.gemma_model==='string'&&!Object.prototype.hasOwnProperty.call(readiness,'vietnamese_model'),'startup readiness reported unexpected translation assets');
 }
 check(document.getElementById('live-lamp').dataset.listening==='false','startup readiness started listening');
 const source='🙂 teh cat.\nKeep this paragraph.';
 const grammar=await window.pywebview.api.local_grammar(source);
 check(grammar.suggestions?.length>0,'Harper returned no suggestion');
 const item=grammar.suggestions.find(s=>s.from==='teh')||grammar.suggestions[0];
 check(item.start===3&&item.end>item.start,'Unicode UTF-16 span was not returned');
 toolTab('grammar');const input=document.getElementById('grammar-in');input.value=source;await runLocalGrammar();await sleep(100);
 const rows=[...document.querySelectorAll('#grammar-suggestions .grammar-suggestion')];const row=rows.find(r=>r.textContent.includes(`${item.from} → ${item.to}`))||rows[0];const apply=row?.querySelector('button');check(apply,`Grammar apply action missing: ${document.getElementById('grammar-suggestions')?.textContent}`);apply.click();
 check(input.value!==source&&input.value.includes('\nKeep this paragraph.'),`apply-one did not preserve paragraph text: ${input.value}`);
 input.value=source;grammarLocalVersion++;runLocalGrammar();input.value='changed';await sleep(80);
 check(input.value==='changed','stale grammar suggestion overwrote newer text');

 const canvas=document.createElement('canvas');canvas.width=10;canvas.height=10;const ctx=canvas.getContext('2d');ctx.fillStyle='#fff';ctx.fillRect(0,0,10,10);
 toolTab('ocr');setOcrImage(canvas.toDataURL('image/png'));await sleep(80);
 check(!document.getElementById('ocr-editor').hidden,'OCR editor did not open');
 const c=ocrCanvas;const before=c.getContext('2d').getImageData(0,0,1,1).data[0];
 document.getElementById('ocr-mode-redact').click();
 c.setPointerCapture=()=>{};c.onpointerdown({offsetX:0,offsetY:0,pointerId:1});c.onpointerup({offsetX:5,offsetY:5,pointerId:1});
 const after=c.getContext('2d').getImageData(0,0,1,1).data[0];check(after===5,'redaction was not opaque');
 document.getElementById('ocr-undo').click();const restored=c.getContext('2d').getImageData(0,0,1,1).data[0];check(restored===before,'undo did not redraw base image');
 const png=c.toDataURL('image/png');check(png.startsWith('data:image/png;base64,'),'PNG export was not encoded');
 ctx.fillStyle='#abc';ctx.fillRect(0,0,10,10);
 setOcrImage(canvas.toDataURL('image/png'));await sleep(80);
 check(document.getElementById('ocr-mode-redact').getAttribute('aria-pressed')==='false' &&
       document.getElementById('ocr-mode-highlight').getAttribute('aria-pressed')==='true' &&
       ocrRects.length===0,'replacing the image did not reset the visible OCR mode');
 document.getElementById('ocr-mode-redact').click();
 c.onpointerdown({offsetX:0,offsetY:0,pointerId:1});c.onpointerup({offsetX:5,offsetY:5,pointerId:1});
 check(c.getContext('2d').getImageData(0,0,1,1).data[0]===5,'redacting the replacement image was not opaque');
 setOcrImage(null);check(document.getElementById('ocr-editor').hidden&&!ocrBaseImage,'removing image did not clear editor state');
 return {local_tools:true};
}catch(e){return {error:String(e)}}
