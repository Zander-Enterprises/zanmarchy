function ChangedFile(i,name,status,mask){
 const partial=mask!==15&&mask!==0
 return `<div class="file ${file===i?'chosen':''}"><input type="checkbox" data-stage="${i}" aria-label="Stage ${name}" aria-checked="${partial?'mixed':!!mask}" ${mask===15?'checked':''} ${locked()||i===5?'disabled':''}><button data-a="file:${i}" ${file===i?'aria-current="true"':''}>${icon('file')}${name}<small data-status="${status}">${status}</small></button></div>`
}
