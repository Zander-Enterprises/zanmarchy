function disability(){
 return locked()?'Read-only':state==='identity'?'Set git config user.email in a terminal.':state==='files'?'Settle routes.ts first.':!staged.some(Boolean)?'Stage a change first.':!title.trim()?'Enter a title.':''
}
function CommitBox(branch,title,body){
 const pushed=state==='pushed'
 return `<form class="commit" id="commitBox">${input('Commit title',title,'title')}<textarea id="body" rows="2" aria-label="Description" placeholder="Description (optional)">${esc(body)}</textarea><small>Kit Example · ${state==='identity'?'No email':'kit@example.com'}</small><button class="btn primary" id="commit" aria-describedby="why" ${disability()?'disabled':''}>Commit to ${esc(branch)} <kbd>Ctrl ↵</kbd></button><small id="why">${disability()||'Only staged changes will be committed.'}</small><div class="divide"><small>Last commit · ${hashes[0]}</small>${commits[0]}${row(btn('Amend','amend','ghost',pushed||locked())+btn('Undo','undo','ghost',pushed||locked()))}${pushed?'<small>Already pushed. Amend and Undo are off.</small>':''}</div></form>`
}
