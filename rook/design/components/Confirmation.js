function Confirmation(title,loss,action,confirm,more=''){
 return stack('<small>Git · '+repoName()+' · '+host+'</small><h2 id="heading">'+title+'</h2><div>'+loss+'</div>'+more+row(btn('Cancel','close').replace('<button','<button autofocus')+btn(action,confirm,'danger')))
}
