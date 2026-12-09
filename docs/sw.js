/* Study player service worker: streams Google Drive files with Range support and keeps the app shell offline. */
const SHELL='sp-shell-v1';
self.addEventListener('install',e=>{self.skipWaiting();e.waitUntil(caches.open(SHELL).then(c=>c.addAll(['./','manifest.webmanifest','icon-192.png','icon-512.png'])).catch(()=>{}))});
self.addEventListener('activate',e=>e.waitUntil(self.clients.claim()));
const MIME={mp4:'video/mp4',m4v:'video/mp4',webm:'video/webm',mov:'video/quicktime',mp3:'audio/mpeg',m4a:'audio/mp4',wav:'audio/wav',ogg:'audio/ogg',opus:'audio/ogg',flac:'audio/flac',aac:'audio/aac',mkv:'video/x-matroska',avi:'video/x-msvideo'};
async function getToken(clientId){
  let c=clientId?await self.clients.get(clientId):null;
  if(!c)c=(await self.clients.matchAll({type:'window'}))[0];
  if(!c)throw new Error('нет открытого окна плеера');
  return new Promise((res,rej)=>{
    const ch=new MessageChannel(),t=setTimeout(()=>rej(new Error('токен Drive не получен')),20000);
    ch.port1.onmessage=ev=>{clearTimeout(t);ev.data&&ev.data.token?res(ev.data.token):rej(new Error((ev.data&&ev.data.error)||'нет токена'))};
    c.postMessage({type:'need-token'},[ch.port2]);
  });
}
async function drive(e,id,name,size){
  try{
    const tok=await getToken(e.clientId||e.resultingClientId);
    const h={Authorization:'Bearer '+tok},rg=e.request.headers.get('Range');
    if(rg)h.Range=rg;
    const r=await fetch('https://www.googleapis.com/drive/v3/files/'+id+'?alt=media&supportsAllDrives=true',{headers:h});
    if(!r.ok&&r.status!==206){
      const txt=await r.text().catch(()=>'');
      return new Response('Drive: HTTP '+r.status+' '+txt.slice(0,200),{status:r.status});
    }
    const ext=(decodeURIComponent(name||'').split('.').pop()||'').toLowerCase();
    const hh=new Headers();
    hh.set('accept-ranges','bytes');
    hh.set('content-type',MIME[ext]||r.headers.get('content-type')||'application/octet-stream');
    const len=r.headers.get('content-length');
    if(len)hh.set('content-length',len);
    if(r.status===206){
      // Content-Range is not readable across origins, so it is rebuilt from the request and the known file size.
      const m=/bytes=(\d*)-(\d*)/.exec(rg||''),total=size>0?size:'*';
      let start=0;
      if(m){if(m[1]!=='')start=+m[1];else if(m[2]!==''&&size>0)start=Math.max(0,size-+m[2])}
      const end=len?start+ +len-1:(m&&m[2]!==''?+m[2]:start);
      hh.set('content-range','bytes '+start+'-'+end+'/'+total);
    }
    return new Response(r.body,{status:r.status,headers:hh});
  }catch(err){return new Response(String(err&&err.message||err),{status:502})}
}
self.addEventListener('fetch',e=>{
  const u=new URL(e.request.url);
  if(u.origin!==location.origin)return;
  const m=u.pathname.match(/\/gdrive\/([A-Za-z0-9_-]+)(?:\/([^/]*))?$/);
  if(m){e.respondWith(drive(e,m[1],m[2],+u.searchParams.get('s')||0));return}
  if(e.request.mode==='navigate'){
    e.respondWith(fetch(e.request).then(r=>{const cp=r.clone();caches.open(SHELL).then(c=>c.put('./',cp));return r}).catch(()=>caches.match('./').then(r=>r||Response.error())));
  }
});
