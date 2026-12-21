// Synthetic view props. No machine access or inference about file safety.
const GiB=1073741824
const fixture=[
['.ollama','Model weights',96,'Managed by Models. Removing weights can break local inference.',[['Qwen3-Coder',38],['Wan 2.2',26],['FLUX.2',18],['Qwen3.5',14]]],
['Videos','Media',64,'',[['Footage',36],['Exports',20],['Renders',8]]],
['Documents/Projects','Code',40,'',[['Moonseed',21],['Night Orchard',13],['Paper Planet',6]]],
['.cache','Caches',30,'',[['Previews',16],['Builds',9],['Thumbnails',5]],'Caches'],
['Applications','Apps',22,'Use the package manager to change applications.',[['Tools',14],['Editors',8]]],
['Documents/Notes','Documents',18,'',[['Research',12],['Archive',6]]],
['Backups','Backups',15,'Recovery copies are controlled by backup policy.'],
['Downloads/partial','Other',10,'',null,'Failed downloads'],
['.local/share/rook/chats','Conversations',8,'Private history. Manage in Settings → Privacy.'],
['Pictures/copies','Media',7,'',null,'Duplicate files'],
['.local/state/logs','Other',6,'',null,'Old logs'],
['.local/quarantine','Security quarantine',4,'Security evidence. Use the approved response flow.']
]
function viewNode([name,kind,amount,locked,parts,finding],index,base='~'){
 if(name==='.ollama')parts=[['models',96]]
 if(name==='models')parts=[['Qwen3-Coder',38],['Wan 2.2',26],['FLUX.2',18],['Qwen3.5',14]]
 const path=base+'/'+name, age=[2,14,3,25,6,35,1,22,7,44,70,8][index%12]
 return {id:path,path,name,kind,bytes:amount*GiB,apparent:amount*GiB*1.125,files:amount*37,age,changed:age+' days ago',locked,finding,hidden:name.startsWith('.'),children:(parts||[]).map(([n,v],i)=>viewNode([n,kind,v,locked,null,finding],i,path))}
}
const home=fixture.map((a,i)=>viewNode(a,i))
const whole=[...fixture.map((a,i)=>viewNode(a,i,'/home/sample')),viewNode(['System','System files',92,'Required by the OS. Use Updates instead.'],3,'')]
const sampleDisk={home,whole,capacity:512*GiB,free:100*GiB,label:'Sample volume',sample:true}

// View-only controller. Never reads the filesystem or submits removal requests.
function mountStorage(host,data,initial='home'){
 if(!data.sample)throw new Error('This design fixture accepts sample data only.')
 const q=s=>host.querySelector(s), all=s=>[...host.querySelectorAll(s)]
 const esc=s=>String(s??'Not checked').replace(/[&<>"']/g,c=>'&#'+c.charCodeAt(0)+';')
 const bytes=n=>n==null?'Not checked':(n/1073741824).toLocaleString('en-US',{maximumFractionDigits:2})+' GiB'
 const sum=(a,f)=>a.reduce((v,n)=>v+f(n),0)
 const button=(a,label,extra='')=>'<button type="button" class="btn" data-act="'+a+'" '+extra+'>'+esc(label)+'</button>'
 const marked=new Map()
 let trail=[],mode='Size',depth=3,hidden=true,apparent=false,list=false,filter='',scene=initial,scope=initial==='whole'?'whole':'home',active=0
 const itemIndex=new Map()
 function index(nodes){for(const n of nodes){itemIndex.set(n.id,n);index(n.children)}}
 index(data[scope])
 const clean=()=>scene==='clean'
 const base=()=>trail.length?trail.at(-1).children:data[scope]
 const amount=n=>mode==='Files'?n.files:apparent?n.apparent:n.bytes
 const unit=n=>mode==='Files'?n.files.toLocaleString('en-US'):bytes(amount(n))
 const eligible=n=>!clean()&&!!n.finding&&!n.locked
 const display=()=>base().filter(n=>(hidden||!n.hidden)&&n.name.toLowerCase().includes(filter.toLowerCase())).sort((a,b)=>amount(b)-amount(a))
 const free=()=>scene==='low'?4*1073741824:data.free
 const markedBytes=()=>sum([...marked.values()],n=>n.bytes)
 const palette={
 'Model weights':['#49336c','#bd9bff'],Media:['#693051','#ff98c7'],Code:['#21456e','#7fbbff'],Caches:['#614416','#f9c35b'],Documents:['#15565d','#61d6e1'],Apps:['#33417c','#9daaff'],Conversations:['#18523e','#68deb0'],'Security quarantine':['#712e39','#ff8990'],Backups:['#404f20','#c6dc75'],'System files':['#414451','#c2c9df'],Other:['#683825','#ffa578']}
 const ages=[['#154f54','#72ded3','This week'],['#274376','#92baff','7–29 days'],['#523672','#c9a2ff','30–59 days'],['#653b26','#ffb279','60+ days']]
 const color=n=>mode==='Age'?ages[n.age<7?0:n.age<30?1:n.age<60?2:3]:(palette[n.kind]||palette.Other)
 const shade=n=>color(n)[0]
 const swatch=(tone,label)=>'<span class="keyitem"><i aria-hidden="true" style="--swatch:'+tone+'"></i>'+esc(label)+'</span>'
 // Weighted binary partition along each region's long axis.
 function boxes(ns,w,h,x=0,y=0){
  if(!ns.length)return []
  if(ns.length===1)return [{n:ns[0],w,h,x,y}]
  const total=sum(ns,amount)||ns.length
  let i=1,part=amount(ns[0])
  while(i<ns.length-1&&Math.abs(part+amount(ns[i])-total/2)<Math.abs(part-total/2))part+=amount(ns[i++])
  let a=part/total
  return w>=h?[...boxes(ns.slice(0,i),w*a,h,x,y),...boxes(ns.slice(i),w*(1-a),h,x+w*a,y)]:[...boxes(ns.slice(0,i),w,h*a,x,y),...boxes(ns.slice(i),w,h*(1-a),x,y+h*a)]
 }
 function tiles(ns,w,h,level=0){
  return boxes(ns,w,h).map(({n,x,y,w:tw,h:th},i)=>{
   const pos='left:'+100*x/w+'%;top:'+100*y/h+'%;width:'+100*tw/w+'%;height:'+100*th/h+'%;'
   const attr=esc(n.path+' · '+n.kind+' · '+unit(n)+(n.locked?' · Locked: '+n.locked:''))
   const children=level+1<depth&&n.children.length&&tw>108&&th>85
   const label=esc(n.name.split('/').pop())
   const hatch=eligible(n)?' hatch':''
   const selected=marked.has(n.id)
   const lock=n.locked?'<img src="data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI+PHBhdGggZmlsbD0ibm9uZSIgc3Ryb2tlPSIjZmFmYWZhIiBzdHJva2Utd2lkdGg9IjEuNjUiIHN0cm9rZS1saW5lY2FwPSJyb3VuZCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIgZD0iTTUgMTBIMTlWMjFINVpNOCAxMFY3QTQgNCAwIDEgMSAxNiA3VjEwIi8+PC9zdmc+" class="tinylock" alt="Locked">':''
   if(level)return '<span class="leaf'+hatch+'" style="'+pos+'--inner:'+shade(n)+';--tint:'+['#0002','#0004','#0001','#0003'][i%4]+'"><b class="miniName">'+label+'</b>'+(th>42?unit(n):'')+(children?'<span class="children">'+tiles(n.children,tw-14,th-45,level+1)+'</span>':'')+'</span>'
   return '<button class="tile'+hatch+(selected?' mark':'')+'" data-i="'+i+'" aria-label="'+attr+(selected?' · Marked':'')+'" title="'+attr+'" aria-pressed="'+(active===i)+'" style="'+pos+'--tile:'+shade(n)+';--stripe:'+color(n)[1]+'"><span class="tilehead">'+lock+'<b>'+(selected?'✓ ':'')+label+'</b></span><span class="tilevalue">'+unit(n)+'</span>'+(children?'<span class="children">'+tiles(n.children,tw-12,th-59,1)+'</span>':'')+'</button>'
  }).join('')
 }
 host.innerHTML='<div class="between wrap"><div class="flex"><select aria-label="Scan location" data-key="scope"><option value="home">Home</option><option value="whole">Whole disk</option></select><nav class="path" aria-label="Disk location"></nav></div><div class="flex"><b data-free></b><select aria-label="Sample state" data-key="scene"><option value="home">Sample · Ready</option><option value="scan">Scanning</option><option value="clean">Nothing reclaimable</option><option value="low">Low free space</option></select></div></div><div class="stack controls"><div class="flex wrap"><div class="flex scale">'+['Size','Files','Age'].map(s=>button(s,s)).join('')+'</div><label><input type="checkbox" data-key="hidden" checked> Hidden files</label><label><input type="checkbox" data-key="apparent"> Apparent size</label><select data-key="depth" aria-label="Depth"><option value="1">Depth 1</option><option value="2">Depth 2</option><option value="3" selected>Depth 3</option></select><input type="search" aria-label="Filter current folder" class="searchbox" placeholder="/ Filter"><button class="btn" data-act="layout">List</button></div><div class="between wrap"><small data-summary></small><span class="flex"><i class="legend hatch"></i> Reclaimable</span></div><div class="keys" aria-label="Map legend" data-keys></div><div role="status" data-note></div></div><div class="bodygrid"><div class="map" aria-label="Disk usage" role="group"></div><div class="inspector"></div></div><div class="between diskfoot wrap"><small><kbd>Space</kbd> Mark　<kbd>Enter</kbd> Open　<kbd>⌫</kbd> Up　<kbd>C</kbd> Review</small><div class="flex"><span data-total aria-live="polite"></span>'+button('review','Review')+button('help','?','aria-label="Shortcuts"')+'</div></div><dialog aria-label="Disk review"></dialog>'
 const map=q('.map'),dialog=q('dialog')
 function draw(focus=false){
 const ns=display()
 active=Math.max(0,Math.min(ns.length-1,active))
 const n=ns[active], total=sum(ns,a=>a.bytes)
 q('[data-key=scope]').value=scope
 q('[data-key=scene]').value=['scan','clean','low'].includes(scene)?scene:'home'
 q('[data-free]').textContent=bytes(free())+' free'
 q('.path').innerHTML=button('root',scope==='home'?'~/':'/')+trail.map((a,i)=>' › '+button('crumb'+i,a.name)).join('')
 q('[data-keys]').innerHTML=mode==='Age'?ages.map(a=>swatch(a[1],a[2])).join(''):[...new Set(ns.map(n=>n.kind))].map(k=>swatch((palette[k]||palette.Other)[1],k)).join('')
 q('[data-summary]').textContent=bytes(total)+' · '+sum(ns,a=>a.files).toLocaleString('en-US')+' files · '+ns.length+' groups'
 q('[data-note]').textContent=scene==='scan'?'Scanning… Previous results shown. Marking paused.':scene==='low'?'Low free space · Large downloads paused.':clean()?'Nothing reclaimable in this scan.':''
 for(const b of all('.scale button'))b.setAttribute('aria-pressed',b.dataset.act===mode)
 q('[data-act=layout]').textContent=list?'Map':'List'
 map.classList.toggle('listmode',list)
 map.innerHTML=!ns.length?'<p>No matching items</p>':list?ns.map((t,i)=>'<button class="nav '+(active===i?'chosen':'')+'" data-i="'+i+'"><span>'+swatch(color(t)[1],'')+esc((marked.has(t.id)?'✓ ':'')+t.name)+'</span><small>'+esc(t.kind)+' · '+unit(t)+'</small></button>').join(''):tiles(ns,map.clientWidth||600,map.clientHeight||430)
 updatePanel()
 if(focus)map.querySelector('[data-i="'+active+'"]')?.focus({preventScroll:!list})
 }
 function updatePanel(){
 const n=display()[active]
 all('[data-i]').forEach(btn=>{btn.setAttribute('aria-pressed',String(+btn.dataset.i===active));if(list)btn.classList.toggle('chosen',+btn.dataset.i===active)})
 const finds=data[scope].filter(eligible)
 q('.inspector').innerHTML=(n?'<div><span class="filetype">Selection</span><div class="stat">'+bytes(n.bytes)+'</div><code class="file">'+esc(n.path)+'</code><p>'+esc(n.kind)+' · Changed '+esc(n.changed)+'</p></div><div class="flex wrap">'+(n.children.length?button('open','Open'):'')+(n.locked?'<span class="flex"><img class="tinylock" src="data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI+PHBhdGggZmlsbD0ibm9uZSIgc3Ryb2tlPSIjZmFmYWZhIiBzdHJva2Utd2lkdGg9IjEuNjUiIHN0cm9rZS1saW5lY2FwPSJyb3VuZCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIgZD0iTTUgMTBIMTlWMjFINVpNOCAxMFY3QTQgNCAwIDEgMSAxNiA3VjEwIi8+PC9zdmc+" alt="">Locked</span>':button('mark',marked.has(n.id)?'Unmark':'Mark',!eligible(n)||scene==='scan'?'disabled':''))+'</div><small>'+esc(n.locked||n.finding&&!clean()&&'Candidate · Review before removal' ||'Excluded from suggested cleanup')+'</small>':'')+'<section><b>Worth a look</b>'+ (finds.map(t=>'<button class="nav" data-find="'+esc(t.id)+'"><span>'+esc(t.finding)+'</span><span class="unit">'+bytes(t.bytes)+'</span></button>').join('')||'<p>Nothing reclaimable</p>')+'</section><section class="meterline"><b>'+esc(data.label)+'</b><div class="metertrack"><span style="width:'+100*(data.capacity-free()-markedBytes())/data.capacity+'%"></span><span style="width:'+100*markedBytes()/data.capacity+'%"></span></div>'+bytes(free())+' free of '+bytes(data.capacity)+'<br><small>'+bytes(markedBytes())+' marked · Estimate only</small></section>'
 q('[data-total]').textContent=marked.size+' marked · '+bytes(markedBytes())
 q('[data-act=review]').disabled=!marked.size||scene==='scan'
 }
 function toggle(n){
 if(!n||!eligible(n)||scene==='scan')return
 if(marked.has(n.id))marked.delete(n.id)
 else{for(const m of marked.values())if(n.path.startsWith(m.path+'/')||m.path.startsWith(n.path+'/'))marked.delete(m.id)
 marked.set(n.id,n)}
 }
 function clearFilter(){filter='';q('.searchbox').value=''}
 function panel(step){
 const total=bytes(markedBytes()),lines=[...marked.values()].map(n=>'<div class="row"><code class="grow">'+esc(n.path)+'</code>'+bytes(n.bytes)+button('remove','×','data-id="'+esc(n.id)+'" aria-label="Unmark '+esc(n.name)+'"')+'</div>').join('')
 const title=step==='help'?'Keyboard shortcuts':step==='result'?'Example result':step==='confirm'?'Permanently delete?':'Review marked items'
 dialog.innerHTML='<div class="stack"><div class="between"><h2>'+title+'</h2>'+button('close','Close','autofocus')+'</div><small>Sample · '+bytes(free())+' free · No disk actions</small>'+(step==='help'?'Arrows or H J K L move. Space marks. Enter opens a group. Backspace goes up. / filters. C reviews. Escape dismisses.':step==='result'?'Example only · '+marked.size+' selected · '+total+'. No files changed. Actual space reclaimed: Not checked.':lines+'<b>'+total+' selected · estimated</b>'+(step==='confirm'?'<p>Permanent removal cannot be undone.</p>'+button('review','Cancel')+button('result','Confirm permanent deletion'): '<p>Trash is the default. Space may stay in use until Trash is emptied.</p>'+button('result','Move to Trash','data-default="true"')+button('confirm','Delete permanently…')))+'</div>'
 if(!dialog.open)dialog.showModal()
 dialog.querySelector('[autofocus]').focus()
 }
 function action(a){
 let n=display()[active]
 if(['Size','Age','Files'].includes(a)){mode=a;active=display().indexOf(n)}
 if(a==='layout')list=!list
 if(a==='root'||a.startsWith('crumb')){trail=trail.slice(0,a==='root'?0:Number(a.slice(5))+1);active=0;clearFilter()}
 if(a==='up'){let last=trail.pop();clearFilter();active=display().indexOf(last)}
 if(a==='open'&&n?.children.length){trail.push(n);active=0;clearFilter()}
 if(a==='mark')toggle(n)
 if(a==='close'){dialog.close();return}
 if(['review','result','confirm','help'].includes(a)){if(a==='help'||marked.size&&scene!=='scan')panel(a);return}
 draw(true)
 }
 const ctl=new AbortController(),on=(type,fn)=>host.addEventListener(type,fn,{signal:ctl.signal})
 let navigableBeforeClick=false
 on('pointerdown',e=>{navigableBeforeClick=e.target.closest('[data-i]')?.dataset.i===String(active)})
 on('click',e=>{
 const b=e.target.closest('button');if(!b)return
 const {i,find,act,id}=b.dataset
 if(i!=null){if(active===+i&&navigableBeforeClick)action('open');else{active=+i;draw(true)}return}
 if(find){trail=[];hidden=true;q('[data-key=hidden]').checked=true;clearFilter();active=display().indexOf(itemIndex.get(find));draw(true);return}
 if(act==='remove'){marked.delete(id);draw();if(marked.size)panel('review');else dialog.close();return}
 if(act)action(act)
 })
 on('input',e=>{if(e.target.matches('.searchbox')){filter=e.target.value;active=0;draw()}})
 on('change',e=>{
 const t=e.target,k=t.dataset.key
 if((k==='scope'||k==='scene')&&marked.size&&!window.confirm('Clear current sample marks and switch view?')){draw();return}
 if(k==='scope'||k==='scene'){if(k==='scope')scope=t.value;else scene=t.value;index(data[scope]);trail=[];active=0;clearFilter();marked.clear()}
 if(k==='depth')depth=+t.value
 if(k==='hidden')hidden=t.checked
 if(k==='apparent')apparent=t.checked
 draw()
 })
 on('keydown',e=>{
 if(dialog.open||e.ctrlKey||e.metaKey||e.altKey||e.target.matches('input,select,textarea'))return
 if(e.key==='/'){e.preventDefault();q('.searchbox').focus();return}
 if(e.key==='c'||e.key==='?'){e.preventDefault();action(e.key==='c'?'review':'help');return}
 if(!map.contains(e.target))return
 const op={' ':'mark',Enter:'open',Backspace:'up'}[e.key]
 if(op){e.preventDefault();action(op);return}
 const dir={ArrowLeft:[-1,0],h:[-1,0],ArrowRight:[1,0],l:[1,0],ArrowUp:[0,-1],k:[0,-1],ArrowDown:[0,1],j:[0,1]}[e.key]
 if(!dir)return;e.preventDefault()
 const cells=[...map.children],pos=c=>{const r=c.getBoundingClientRect();return [r.left+r.width/2,r.top+r.height/2]}
 const [x,y]=pos(cells[active]);let best=Infinity,next=active
 cells.forEach((c,i)=>{let [u,v]=pos(c);u-=x;v-=y;let along=u*dir[0]+v*dir[1],cross=Math.abs(v*dir[0]-u*dir[1]);if(along>1&&along+2*cross<best){next=i;best=along+2*cross}})
 active=next;draw(true)
 })
 on('focusin',e=>{let i=e.target.dataset.i;if(i!=null&&active!==+i){active=+i;updatePanel()}})
 if(['marked','review','confirm','result'].includes(initial))data.home.filter(eligible).slice(0,2).forEach(toggle)
 const ro=new ResizeObserver(()=>{if(map.clientWidth)draw(map.contains(document.activeElement))});ro.observe(map)
 draw()
 if(['review','confirm','result'].includes(initial)&&map.clientWidth)panel(initial)
 return ()=>{ctl.abort();ro.disconnect();host.replaceChildren()}
}

let release
function startDisk(){
 release?.()
 const host=document.querySelector('.stage:target .disk')||(!document.querySelector('.stage')&&document.querySelector('.disk'))
 release=host?mountStorage(host,sampleDisk,host.dataset.scene):null
}
window.addEventListener('hashchange',startDisk)
startDisk()
