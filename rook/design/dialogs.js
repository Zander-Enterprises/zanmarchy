const search=label=>'<input class="text" id="search" type="search" aria-label="'+label+'" placeholder="'+label+'">'
const option=(label,action,off=false)=>'<div data-item>'+btn(label,action,'entry',off)+'</div>'
const panel=(name,html,cancel='Close')=>stack('<h2 id="heading">'+name+'</h2>'+html+btn(cancel,'close'))
const gallery=()=>panel('Git · Sample states',search('Find a screen or number')+cases.map(([name,...ids],i)=>'<div data-item><b>'+(50+i)+' · '+name+'</b>'+row(ids.map(id=>btn(id.replace(/([A-Z])/g,' $1').toLowerCase(),'sample:'+id,'ghost')).join(''))+'</div>').join(''))
function modal(id){
 const confirm=Confirmation,target=esc(branch),from=esc(source)
 const finalHash=extra==='latest'?'c09db31'+sha.slice(7):pr?'12cdf34'+sha.slice(7):sha
 switch(id){
 case 'gallery':return gallery()
 case 'keys':return panel('Keyboard','<p>Ctrl K · Sample states<br>Ctrl B · Sidebar<br>Ctrl Enter · Commit from the form<br>Space · Toggle staging or pick a line<br>Shift ↑ ↓ · Extend lines<br>S · Stage or unstage picked lines<br>Escape · Close or clear selection</p>')
 case 'hosts':return panel('Host',option('Forgejo · Source of truth','host:Forgejo')+option('GitHub · '+(repo===0?'Read-only mirror':kind()),'host:GitHub'))
 case 'repos':return panel('Repository · '+host,search('Search repositories')+'<b>Projects</b>'+repos.slice(0,2).map((r,i)=>option(r+' · '+kindsRepo[i],'repo:'+i)).join('')+'<b>Only on this PC</b>'+option('Night Orchard · Unknown','repo:2')+'<b>Forgejo</b>'+option('Pebble Lab · No GitHub remote','repo:3')+btn('Clone from '+host,'clone'))
 case 'githubOnly':return confirm('Does Forgejo really have no copy?',repoName()+' · Allow pushes and merges on GitHub for this repository. Rook asks once per repository.','Yes, GitHub only','accept')
 case 'more':return panel('Git · '+host,btn('Fetch from '+host,'run','',blocked())+btn('Force-push to '+host,'force','',blocked())+btn('Stashes','saved','',locked())+btn('Clone','clone')+btn('Doctor','doctor')+btn('Shortcuts','keys'))
 case 'force':return confirm('Force-push to '+host+'?',repoName()+' / '+target+' · Remove 3 commits from '+host+' (712ce40, 815ce11, 198aded).','Remove 3 commits','forced')
 case 'diverged':return panel('Both sides changed','<p>3 commits on '+host+' · 2 on this PC</p>'+btn('Pull 3 commits from '+host,'run')+btn('Force-push to '+host,'force','',blocked()))
 case 'file':case 'line':case 'hunk':{
 const scope=id==='file'?'all edits':id==='line'&&file?'selected line 12':id==='line'?'selected lines '+[1,2,4,8].filter(b=>picked&b).map(b=>({1:14,2:15,4:33,8:34})[b]).join(', '):'hunk '+(Number(extra||0)+1)
 return confirm('Discard '+scope+'?',(special[state]?.[0]||names[file])+' · '+target+'. A copy goes to the Trash before these edits are removed.','Discard '+(id==='line'?'selection':id),'discard:'+id)}
 case 'stash':return panel('Stash changes',input('Stash name','Map spacing')+'<p>Save tracked changes on '+target+' and clear them from this folder.</p>'+btn('Create stash','stashed','primary'),'Cancel')
 case 'saved':return panel('Stashes · '+repoName(),btn('Create stash','stash')+(deleted?'No stashes':option('Map spacing · map-labels · 2 files','inspect')))
 case 'inspect':return panel('Map spacing','<b>src/map.ts · src/pins.ts</b><pre class="code">− const gap = 4\n+ const gap = 8\n+ export type Pin = { x: number }</pre>'+row(btn('Restore','restore')+btn('Delete stash','deleteStash')))
 case 'restore':return panel('Restore Map spacing?','Apply two files to '+target+'. Keep the stash if there are conflicts.'+btn('Restore changes','restored'),'Cancel')
 case 'deleteStash':return confirm('Delete Map spacing?','Lose the saved edits to src/map.ts and src/pins.ts. This cannot be undone.','Delete stash','deleted')
 case 'branches':return panel('Local branches',search('Search branches')+[...new Set([branch,...branchNames])].filter(b=>b!==extra||extra!=='night-sky').map(b=>option(esc(b)+(branch===b?' · Current':''),'switch:'+esc(b),b===branch||locked())).join('')+row(btn('Create branch','create','',locked())+btn('Delete night-sky','deleteBranch','',locked()||branch==='night-sky'||extra==='night-sky')))
 case 'create':return panel('Create from '+target,input('Branch name','trail-key')+btn('Create and switch','created'),'Cancel')
 case 'deleteBranch':return confirm('Delete night-sky?','Remove the local branch. Its 2 unmerged commits, f02c518 and be4d370, will lose their branch reference.','Delete branch','branchDeleted')
 case 'dirty':return panel('Cannot switch branches','Local changes to src/map.ts would be overwritten.'+btn('Stash changes','stash'),'Cancel')
 case 'merge':return panel('Merge into '+target,'<label>Incoming branch <select id="source">'+branchNames.filter(b=>b!==branch).map(b=>'<option '+(source===b?'selected':'')+'>'+b+'</option>').join('')+'</select></label><p>'+(source==='night-sky'?'2 commits · Add night tiles, dim pins<br>Conflict expected in routes.ts':'1 commit · Keep labels visible<br>No conflicts expected')+'</p>'+btn('Merge into '+target,branch==='main'?'defaultBranch':'begin','primary'),'Cancel')
 case 'defaultBranch':return confirm('Merge into main?',from+' will change the default branch on this PC. Consider a pull request on '+host+' for review.','Merge into main','begin',btn('Open pull request','newRequest'))
 case 'ours':case 'theirs':{
 const ours=id==='ours'
 return confirm('Keep '+(ours?target:from)+'?','Replace routes.ts with the '+(ours?target:from)+' version. The '+(ours?from:target)+' edits and manual resolutions go to the Trash as a copy.','Keep '+(ours?target:from),'settle')}
 case 'abort':return confirm('Abort the outside merge?','Discard manual resolutions in routes.ts and stop the merge of '+from+' into '+target+'.','Abort merge','aborted')
 case 'clone':return panel('Clone from '+host,row(btn('Forgejo','cloneHost:Forgejo',host==='Forgejo'?'chosen':'')+btn('GitHub','cloneHost:GitHub',host==='GitHub'?'chosen':''))+search('Search '+host)+option('Moonseed · Already on this PC','',true)+option('Star Paper · '+host,'choose')+'<label>Target folder'+input('Target folder','~/Documents/Projects/Star-Paper')+'</label>'+btn('Clone Star Paper from '+host,'cloning','primary'),'Cancel')
 case 'also':return panel('Forgejo has this one too','Star Paper · GitHub will be read-only. Clone the Forgejo copy.'+btn('Use Forgejo','cloneHost:Forgejo'),'Cancel')
 case 'exists':return panel('Folder exists','~/Documents/Projects/Star-Paper already exists. Choose an empty folder.'+btn('Change folder','clone'))
 case 'progress':return panel('Cloning from '+host,'Star Paper · 42%<progress value="42" max="100" aria-label="Clone progress"></progress>','Cancel')
 case 'newRequest':return panel('Open on '+host,esc(branch==='main'?source:branch)+' → main'+input('Title','Keep labels visible')+'<textarea class="text" aria-label="Description">Show labels at zoom two.</textarea>'+btn('Open pull request on '+host,'opened','primary',blocked()),'Cancel')
 case 'review':return confirm('Merge #'+(24-pr)+' into main?',host+' · '+repoName()+' · Default branch<br>'+checks()+'<pre>'+finalHash+'</pre>','Merge into main on '+host,pr?'merged':'arrived','<label>Method <select id="method"><option>Squash</option><option>Merge commit</option><option>Rebase</option></select></label>')
 case 'undo':return confirm('Undo '+hashes[0]+'?','Remove the last local commit from '+target+'. Keep the edits staged.','Undo commit','undone')
 }
}
