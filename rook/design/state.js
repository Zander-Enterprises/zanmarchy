let discardedBits=0
const cases=[
['Workspace','changes','rail'],
['Repositories','repos'],
['Repository kind','githubOnly','unknown','noRemote'],
['Promotion','mirror'],
['Direct push','direct'],
['Availability','empty','missing','unreachable','setup','auth','offline','never','unchecked'],
['Files','files'],
['Diff','unified','split'],
['Commit','draft','pushed','identity','unstaged'],
['Working tree','clean','hook','refresh'],
['Previews','binary','image','large','submodule','lfs'],
['Discard','file','hunk','line','discarded','trash'],
['Stashes','stash','saved','inspect','restore','deleteStash','kept'],
['Branches','branches','create','deleteBranch','dirty','ignored'],
['Sync','current','fetch','pull','push','publish','diverged','running','offline','never'],
['Force push','force'],
['History','history'],
['Merge','merge','defaultBranch'],
['Conflicts','conflicts','ours','theirs','mergeBlocked','reopened','abort','settled'],
['Clone','clone','progress','exists','also'],
['Pull requests','requests','none'],
['Open request','newRequest','pushFirst','already'],
['Review merge','review','arrived'],
['Sessions','session','engine'],
['Doctor','doctor']]
const names=['src/map.ts','src/pins.ts','old-map.css','key → legend.ts','notes.md','routes.ts']
const kinds=['Changed','Added','Deleted','Renamed','New','Conflicted']
const special={binary:['map.bin','Binary file · No text preview'],image:['moon.svg','Image · 160 × 96'],large:['tiles.csv','84 MB · Too large to preview'],submodule:['tiles','Submodule · 1fe277a → 93ac124'],lfs:['atlas.tif','Git LFS pointer · 72 MB · Content stored separately']}
const commits=['Keep labels inside the map','Set the minimum zoom','Draw the north marker','Add the trail legend']
const hashes=['e71af29','12cdf34','fb432c0','803ef17']
const sha='e71af29b0835be40f02a16048d790c8c85bca269'
const repos=['Moonseed','Paper Planet','Night Orchard','Pebble Lab']
const kindsRepo=['Forgejo-first','GitHub only','Unknown','Forgejo-first']
const branchNames=['map-labels','main','night-sky']
const esc=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;')
const btn=(label,action,cls='',off=false)=>`<button type="button" class="btn ${cls}" data-a="${action}" ${off?'disabled':''}>${label}</button>`
const input=(name,value='',id='field')=>`<input id="${id}" class="text" aria-label="${name}" placeholder="${name}" value="${esc(value)}">`
const stack=html=>`<div class="flow">${html}</div>`
const row=html=>`<div class="tools">${html}</div>`
const icon=key=>`<svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true"><path d="${({server:'M3 3h18v7H3zM3 14h18v7H3zM7 6h1m-1 11h1',repo:'M5 4q0-2 2-2h12v16H7q-2 0-2 2V4m0 16q0 2 2 2h12V18M9 6h6',branch:'M6 3v12m0 0q12 0 12-6M3 18a3 3 0 1 0 6 0 3 3 0 1 0-6 0M15 6a3 3 0 1 0 6 0 3 3 0 1 0-6 0',panel:'M3 4h18v16H3zM9 4v16',file:'M5 2h9l5 5v15H5zM14 2v6h5',down:'M7 10l5 5 5-5',up:'M12 20V4m-6 6 6-6 6 6',clock:'M3 12a9 9 0 1 0 9-9Q6 3 3 8M3 3v5h5m4 0v5l3 2'})[key]}"/></svg>`
const switcher=(label,value,key,action)=>btn(icon(key)+'<span><small>'+label+'</small><b>'+esc(value)+'</b></span>'+icon('down'),action,'switch')
let state,host,repo,branch,mode,tab,file,staged,picked,tip,sync,detail,title,body,extra,accepted=new Set(),removed,deleted,pr,method,source
function reset(id){
 discardedBits=0;state=id;repo=({githubOnly:1,unknown:2,noRemote:3})[id]??0
 host=['githubOnly','mirror','noRemote','unknown','auth','also'].includes(id)?'GitHub':'Forgejo'
 branch=id==='defaultBranch'?'main':'map-labels'
 source=branch==='main'?'map-labels':'night-sky'
 mode=id==='split'?'Split':'Unified'
 file=detail=0;removed=false;deleted=false;pr=0;method='Squash';extra=''
 title=id==='draft'?'Improve label spacing':'';body=''
 staged=id==='unstaged'?[0,0,0,0,0,0]:[3,15,0,15,0,0]
 picked=id==='line'?1:0;tip=''
 sync=cases[14].includes(id)?id:id==='pushed'?'current':'push'
 tab=cases[16].includes(id)?'History':cases.slice(20,23).some(c=>c.includes(id))?'Pull requests':'Changes'
 if(id==='githubOnly')accepted.delete(1)
}
const repoName=()=>repos[repo],kind=()=>kindsRepo[repo]
const mirror=()=>host==='GitHub'&&repo===0
const reason=()=>({
 offline:'Offline · Last fetch 09:42',never:'Forgejo has never been reached. Fetch from Forgejo before pushing.',direct:'This clone still pushes to GitHub directly. Set the push URL to Forgejo in a terminal.',missing:'Git is missing. Run sudo pacman -S git in a terminal.',unreachable:host+' is unreachable. Check the connection in a terminal with git remote -v and git fetch.',setup:'Forgejo is not set up. Configure forgejo-api in a terminal.',auth:'GitHub is signed out. Run gh auth login in a terminal.',unchecked:'Remote status · Not checked',empty:'No repositories in ~/Documents/Projects.'
})[state]|| (repo===2?'Unknown · Verify the Forgejo copy before pushing.':host==='GitHub'&&repo===3?'This copy has no GitHub remote.':host==='Forgejo'&&repo===1?'No Forgejo remote. Choose GitHub.':mirror()?'Read-only · Forgejo is the source of truth.':repo===1&&!accepted.has(1)?'Confirm this GitHub-only repository first.':'')
const blocked=()=>!!reason()||sync==='running'
const locked=()=>mirror()||['missing','empty'].includes(state)
const path=()=>'~/Documents/Projects/'+repoName()
