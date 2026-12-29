// After build-web.sh: produce the automatic UI as one local file. No CDN,
// server, ROM, video, npm installation, or file:// cross-origin imports.
import {readFileSync,writeFileSync} from 'node:fs';
const read=path=>readFileSync(new URL(`public/${path}`,import.meta.url),'utf8');
const base64=readFileSync(new URL('pkg/dq9_at_bg.wasm',import.meta.url)).toString('base64');
function replace(source,match,replacement){
  if(source.split(match).length!==2)throw Error(`Expected one occurrence: ${match}`);
  return source.replace(match,()=>replacement);
}
const body=name=>replace(read(`web/${name}.js`),"import init,{Engine} from '../pkg/dq9_at.js';",'');
const runner=replace(body('auto'),"import {gpuScaler} from './scale.js';",read('web/scale.js'));
const auto=replace(replace(runner,"import {openMP4,decode} from './mp4.js';",''),
  "new Worker(new URL('./compute.js',import.meta.url),{type:'module'})", "new Worker(computeURL,{name:'compute'})");
const worker=`function boot(){
${read('pkg/dq9_at.js')}
const init=()=>__wbg_init({module_or_path:Uint8Array.from(atob('${base64}'),c=>c.charCodeAt(0))});
${read('web/mp4.js')}
if(self.name==='compute'){${body('compute')}}else{
  // A file: page and its child have different opaque origins. Mint the
  // nested worker URL in the worker that will actually use it.
  const computeURL=URL.createObjectURL(new Blob([boot.toString(),'\\nboot();'],{type:'text/javascript'}));
  ${auto}
}}
boot();`;
// A file: document has an opaque origin. Chromium rejects module workers
// for this origin, so the already linked script must be a classic worker.
const linked=replace(worker,'export { initSync, __wbg_init as default };','')
  .replaceAll(/^export /gm,'').replaceAll('import.meta.url','self.location.href');
const main=replace(replace(read('web/automatic.js'),"new URL('./auto.js',import.meta.url),{type:'module'}",'workerURL'),
  "import {preview,report,resetReview,finishReview} from './review.js';",read('web/review.js'));
const html=replace(read('index.html'),'<script src="coi-serviceworker.min.js"></script>','').split('<script type="module" src="web/automatic.js">');
if(html.length!==2)throw Error('Missing automatic UI');
const contents=JSON.stringify(linked).replaceAll('<','\\u003c');
writeFileSync(new URL('pkg/dq9-at.html',import.meta.url),`${html[0]}
<script type="module">
const workerURL=URL.createObjectURL(new Blob([${contents}],{type:'text/javascript'}));
${main}
</script></html>`);
