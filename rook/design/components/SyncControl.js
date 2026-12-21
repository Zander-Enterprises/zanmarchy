function SyncControl(status,host){
 if(status==='running')return row('<span aria-busy="true">Connecting to '+host+'…</span>'+btn('Cancel','stop'))
 if(reason())return btn((state==='offline'?'Offline':state==='unchecked'?'Not checked':'Push unavailable')+' · '+host,'', '',true)
 const label={current:'Up to date · '+host,fetch:'Fetch from '+host,pull:'Pull 3 commits from '+host,push:'Push 2 commits to '+host,publish:'Publish branch to '+host,diverged:'Both sides changed · '+host}
 return btn((status==='push'?icon('up'):'')+label[status],status==='diverged'?'diverged':'run',status==='push'?'primary':'',status==='current')
}
