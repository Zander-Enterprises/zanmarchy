const root=document.querySelector('#git'),get=id=>document.getElementById(id)
let trigger='',returnTo='',previous=''
function focusAction(key){
 const el=[...root.querySelectorAll('[data-a]')].find(b=>b.dataset.a===key&&!b.disabled)
 ;(el||root.querySelector('[aria-current]'))?.focus({preventScroll:false})
}
function render(focus=''){
 const offsets=[...root.querySelectorAll('.column,.files')].map(el=>el.scrollTop)
 root.innerHTML=frame()
 root.querySelectorAll('[data-stage]').forEach(c=>c.indeterminate=c.getAttribute('aria-checked')==='mixed')
 root.querySelectorAll('.column,.files').forEach((el,i)=>el.scrollTop=offsets[i]||0)
 if(focus)focusAction(focus)
 else get('result')?.focus()
}
function show(id){
 const d=root.querySelector('dialog')
 if(!d.open)returnTo=trigger
 d.innerHTML=modal(id)
 if(!d.open)d.showModal()
 ;(d.querySelector('.danger')?d.querySelector('[data-a=close]'):d.querySelector('input:not(:disabled),select,button:not(:disabled)'))?.focus()
 d.scrollTop=0
}
function loadCase(id){
 reset(id);document.body.classList.toggle('rail',id==='rail')
 render('tab:'+tab)
 if(modal(id)&&id!=='diverged'){trigger='gallery';show(id)}
}
function changeMask(bits){
 const mask=staged[file]
 staged[file]=(mask&bits)===bits?mask&~bits:mask|bits
 if(file)staged[file]=mask?0:15
}
function act(action){
 const [a,v]=action.split(':')
 tip=''
 let focus=action
 switch(a){
 case 'sample':loadCase(v);return
 case 'close':root.querySelector('dialog').close();focusAction(returnTo);return
 case 'rail':document.body.classList.toggle('rail');return
 case 'host':host=v;state='changes';sync='push';focus='hosts';break
 case 'repo':{const currentHost=host;reset('changes');repo=+v;host=currentHost;focus='repos';break}
 case 'accept':accepted.add(repo);tip='Push and merge enabled for '+repoName()+' on GitHub.';break
 case 'tab':tab=v;focus=action;if(['session','doctor','clean'].includes(state))state='changes';break
 case 'mode':mode=v;break
 case 'file':if(v===undefined)return show(a);file=+v;picked=0;break
 case 'toggle':changeMask(+v);break
 case 'pick':picked^=+v;break
 case 'lines':if(picked){changeMask(picked);picked=0;focus='toggle:15'}break
 case 'hunk':extra=v;return show(a)
 case 'discard':if(v==='file'){removed=file;staged[file]=0}else {let mask=v==='line'?picked:extra==='1'?12:3;staged[file]&=~mask; discardedBits|=mask;picked=0}
 tip='Discarded edits. A copy is in the Trash.';break
 case 'run':previous=sync;sync='running';focus='stop';break
 case 'stop':sync=previous||'fetch';tip='Transfer cancelled.';break
 case 'forced':sync='current';tip='Force-pushed to '+host+'.';break
 case 'amend':get('title').value=title=commits[0];get('title').dispatchEvent(new Event('input',{bubbles:true}));get('title').focus();return
 case 'undone':tip='Commit undone. Changes kept staged.';break
 case 'stashed':state='clean';tip='Changes stashed.';break
 case 'deleted':deleted=true;return show('saved')
 case 'restored':state='changes';tip='Stash restored.';break
 case 'switch':if(state!=='clean'&&v!=='night-sky')return show('dirty')
 if(v==='night-sky')state='ignored';else branch=v;focus='branches';break
 case 'created':if(!get('field').value.trim())return get('field').focus()
 branch=get('field').value.trim().replace(/[^a-zA-Z0-9_/-]/g,'-');sync='publish';focus='branches';break
 case 'branchDeleted':extra='night-sky';focus='branches';break
 case 'detail':detail=+v;break
 case 'begin':state=source==='night-sky'?'conflicts':'changes';if(state==='changes')tip='Merged into '+branch;else focus='ours';break
 case 'editor':tip='Editor preview · routes.ts';break
 case 'settle':state='settled';focus='finished';break
 case 'finished':case 'aborted':state='changes';tip=a==='finished'?'Merge finished.':'Merge aborted.';break
 case 'cloneHost':host=v;render();trigger='repos';return show('clone')
 case 'choose':get('field').focus();return
 case 'cloning':return show(get('field').value===path()?'exists':host==='GitHub'?'also':'progress')
 case 'pr':pr=+v;if(state==='arrived'&&!pr){focus='latest';break}state='requests';break
 case 'opened':case 'already':tab='Pull requests';state='already';break
 case 'arrived':state='arrived';focus='latest';break
 case 'latest':extra='latest';state='requests';render();trigger='review';return show('review')
 case 'merged':tip='Merged into main on '+host+'.';break
 case 'copy':navigator.clipboard?.writeText(queue).then(()=>{tip='Command copied.';render()}).catch(()=>{tip='Select the command to copy it.';render()});return
 case 'session':case 'changes':case 'requests':case 'doctor':state=a;tab=a==='requests'?'Pull requests':'Changes';break
 default:return show(a)
 }
 render(tip?'':focus)
 if(['host','repo'].includes(a)&&host==='GitHub'&&repo===1&&!accepted.has(1))show('githubOnly')
}
root.onclick=e=>{const b=e.target.closest('[data-a]');if(!b||b.disabled)return
 if(!b.closest('dialog'))trigger=b.dataset.a
 act(b.dataset.a)}
root.onchange=e=>{
 const c=e.target
 if(c.dataset.stage!==undefined){const n=c.dataset.stage;staged[n]=c.checked?15:0;render();root.querySelectorAll('[data-stage]')[n]?.focus()}
 if(c.id==='source'){source=c.value;show('merge');get('source').focus()}
}
root.oninput=e=>{
 const c=e.target
 if(c.id==='search')root.querySelectorAll('[data-item]').forEach(el=>el.hidden=!el.textContent.toLowerCase().includes(c.value.toLowerCase()))
 if(c.id==='title'){title=c.value;get('commit').disabled=!!disability();get('why').textContent=disability()||'Only staged changes will be committed.'}
 if(c.id==='body')body=c.value
}
root.onsubmit=e=>{e.preventDefault();if(!disability()&&state!=='hook'){state='clean';tip='Committed staged edits to '+branch+'.';render()}}
document.onkeydown=e=>{if(document.body.classList.contains('catalog'))return;
 const d=root.querySelector('dialog')
 if(e.key==='Escape'){
 if(d.open){e.preventDefault();act('close')}
 else if(picked){picked=0;render(trigger)}
 return
 }
 if(d.open)return
 if(e.ctrlKey&&['k','b'].includes(e.key)){e.preventDefault();act(e.key==='k'?'gallery':'rail')}
 if(e.ctrlKey&&e.key==='Enter'&&e.target.closest('#commitBox')){e.preventDefault();get('commit').click()}
 if(e.target.closest('.line')){
 if(e.key.toLowerCase()==='s'&&!e.ctrlKey){e.preventDefault();act('lines')}
 if(e.shiftKey&&['ArrowDown','ArrowUp'].includes(e.key)){
 e.preventDefault();const list=[...root.querySelectorAll('button.line')],next=list[list.indexOf(e.target)+(e.key==='ArrowDown'?1:-1)]
 if(next){picked|=+e.target.dataset.a.split(':')[1]|+next.dataset.a.split(':')[1];render(next.dataset.a)}
 }
 }
}
function route(){
 const id=location.hash.slice(1)
 const library=!id||id.startsWith('v')
 document.body.classList.toggle('catalog',library)
 if(library){
  root.querySelector('dialog[open]')?.close()
  document.body.classList.remove('rail')
  window.scrollTo?.(0,0)
  return
 }
 loadCase(id)
}
window.onhashchange=route;route()
