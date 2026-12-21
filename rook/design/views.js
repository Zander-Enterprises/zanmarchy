const queue='promote Moonseed'
function notices(){
 let msg=reason()
 if(mirror())msg+=' 3 commits await promotion outside Rook. <code>'+queue+'</code> '+btn('Copy command','copy')
 if(repo===1&&host==='GitHub'&&!accepted.has(1))msg+=btn('Review','githubOnly')
 if(state==='never')msg+=btn('Fetch from Forgejo','run')
 if(state==='unchecked')msg+=' · Commits waiting: Not checked · Checks: Not checked · Last fetch: Not checked'
 if(state==='empty')msg+=btn('Clone','clone')
 msg+=({hook:'Commit stopped · pre-commit exited 1<pre>src/map.ts:14  Missing semicolon</pre>',refresh:'The file changed. This view was refreshed.',discarded:'Changes discarded. A copy is in the Trash.',trash:'Trash unavailable. Nothing was discarded.',kept:'Stash kept because of conflicts. Resolve routes.ts.',ignored:'Cannot switch to main. The ignored file .env would be overwritten. Move it first.',mergeBlocked:'Merge refused. Move the ignored file .env first.',reopened:'Merge already in progress when Rook opened. Started outside Rook.',engine:'An engine is working in this folder. Files may change. Engines cannot access Git.',arrived:'A new commit arrived. Please look again. '+btn('Review latest commit','latest'),pushFirst:'Push the branch first. '+btn('Push 2 commits to '+host,'run','',blocked()),already:'A pull request is already open. '+btn('View #24','requests')})[state]||''
 return (msg?'<div class="notice" role="status">'+msg+'</div>':'')+(tip?'<div class="notice" role="status" tabindex="-1" id="result">'+esc(tip)+'</div>':'')
}
function changes(){
 if(['missing','empty'].includes(state))return ''
 if(state==='clean')return '<section class="reading"><h2>Nothing changed</h2>'+esc(branch)+' · Working tree clean</section>'
 const sample=special[state],list=sample?[sample[0]]:names.slice(0,state==='files'?6:5)
 const left='<div class="files"><div class="tools strip"><b class="grow">'+(list.length-Number(removed!==false))+' changed files</b>'+btn('Stash','stash','ghost',locked())+'</div>'+list.map((name,i)=>removed===i?'':ChangedFile(i,name,kinds[i],staged[i])).join('')+'</div>'+CommitBox(branch,title,body)
 let right=row('<b class="grow">'+icon('file')+' '+list[file]+'</b>'+btn(staged[file]===15?'Unstage file':'Stage file','toggle:15','',locked()||file===5)+btn('Discard file','file','ghost',locked()||file===5))
 if(removed===file)right='<h2>File discarded</h2>'
 else if(sample)right+='<p>'+sample[1]+'</p>'+(state==='image'?'<svg width="160" height="96" role="img" aria-label="Sample crescent" viewBox="0 0 160 96"><path fill="currentColor" d="M88 9A39 39 0 1 0 119 66A36 36 0 0 1 88 9"/></svg>':'')
 else if(file===5)right+=btn('Review conflict','conflicts')
 else if(file===3)right+='<p>Renamed · Content unchanged</p>'
 else right+=Diff(file?[[[(['','export type Pin = { x: number, y: number }','.map { margin: 0 }','','# Map notes'])[file],file===2?1:2]]]:hunks.map(h=>h.filter(([,bit])=>!(bit&discardedBits))),mode,!locked(),staged[file])
 return columns(left,'<div class="strip flow">'+right+'</div>')
}
const columns=(left,right)=>'<section class="work"><div class="left column">'+left+'</div><article class="column">'+right+'</article></section>'
function historyView(){
 return columns(commits.map((c,i)=>CommitRow(i,c,hashes[i])).join(''),'<section class="reading"><h2>'+commits[detail]+'</h2><code>'+hashes[detail]+' · Kit Example</code><b>1 file · src/map.ts</b>'+Diff(detail?[[['// '+commits[detail],2]]]:hunks,mode,false)+'</section>')
}
const checks=()=>state==='none'?'No checks':pr?'1 passed':'1 passed · 1 failed · 1 running · 1 skipped'
function requests(){
 return columns('<div class="strip">'+btn('Open pull request on '+host,'newRequest','',blocked())+'</div>'+['Keep labels visible','Add night tiles'].map((s,i)=>btn('#'+(24-i)+' '+s+'<small>'+(i?'1 passed':state==='none'?'No checks':'1 failed · 1 running')+'</small>','pr:'+i,'entry'+(pr===i?' chosen':''))).join(''),
 '<div class="reading"><small>'+host+' / '+repoName()+' / #'+(24-pr)+'</small><h2>'+(pr?'Add night tiles':'Keep labels visible')+'</h2><p>'+(pr?'Load the dark map after sunset.':'Show map labels at zoom level two.')+'</p><code>'+(pr?'night-sky':'map-labels')+' → main</code><b>Commits</b>'+commits.slice(pr,2).map((c,i)=>'<code>'+hashes[i+pr]+' '+c+'</code>').join('')+'<b>Checks · '+checks()+'</b><div>'+(state==='none'?'None configured':[['Build','✓ Passed'],['Lint','× Failed'],['Tests','◷ Running'],['Publish','– Skipped']].slice(0,pr?1:4).map(c=>CheckRow(...c)).join(''))+'</div>'+btn('Review merge on '+host,'review','',blocked()||state==='arrived')+'</div>')
}
function content(){
 if(['reopened','conflicts','settled','abort','ours','theirs'].includes(state))return '<div class="sheet"><section class="reading"><h2>Merge '+esc(source)+' into '+esc(branch)+'</h2>'+(state==='settled'?'0 files left': '1 file left'+ConflictRow('routes.ts',branch,source))+row(btn('Abort merge',state==='reopened'||state==='abort'?'abort':'aborted')+btn('Finish merge','finished','primary',state!=='settled'))+'</section></div>'
 if(state==='doctor')return '<section class="reading"><h2>Doctor · Git tools</h2>'+CheckRow('git','Ready')+CheckRow('gh','Signed out · Run gh auth login')+CheckRow('forgejo-api','Missing · Install forgejo-api in a terminal')+'</section>'
 if(state==='session')return '<section class="reading"><small>Project session · '+path()+'</small><h2>Map labels</h2><p>Review the spacing on the trail map.</p>'+btn('Open in Git','changes')+'</section>'
 return tab==='History'?historyView():tab==='Pull requests'?requests():changes()
}
function frame(){
 return '<header class="bar">'+btn(icon('panel')+'<span class="sr">Toggle sidebar</span>','rail','ghost')+'<a href="#vindex" class="btn ghost">Rook</a><b class="crumb">Git　<span class="sub">'+kind()+'</span></b>'+btn('Start a session here','session','ghost')+btn('Sample data · States','gallery')+'</header>'+
 '<div class="tools pad">'+HostSwitcher(host)+RepositorySwitcher(state==='empty'?'Choose repository':repoName())+switcher('Branch',state==='empty'?'—':branch,'branch','branches')+'<div class="choice">'+SyncControl(sync,host)+'</div></div>'+
 '<nav class="tools tabs" aria-label="Git">'+['Changes','History','Pull requests'].map(x=>btn(x,'tab:'+x,'tab').replace('data-a',tab===x?'aria-current="page" data-a':'data-a')).join('')+'<div class="choice">'+btn('Merge','merge','ghost',blocked())+btn('More '+icon('down'),'more','ghost')+'</div></nav>'+notices()+content()+
 '<footer class="foot"><code class="grow">'+(state==='empty'?'~/Documents/Projects':path())+'</code>'+host+' · Sample data　'+btn('Shortcuts','keys','ghost')+'</footer><dialog aria-labelledby="heading"></dialog>'
}
