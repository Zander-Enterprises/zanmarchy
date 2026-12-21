const hunks=[
 [['export function label(pin: Pin) {'],['  const { x, y } = pin'],['  const gap = 4',1],['  const gap = 8',2],['  return { x, y: y - gap }'],['}']],
 [['export function visible(zoom: number) {'],['  return zoom > 2',4],['  return zoom >= 2',8],['}']]
]
function Diff(data,mode,edit,mask=0){
 const split=mode==='Split'
 function lines(rows,side,n){
 return '<div>'+rows.filter(([,bit])=>!bit||side===0||(bit&5?side===1:side===2)).map(([text,bit],i)=>{
 const sign=!bit?'':bit&5?'−':'+',tag=bit&&edit?'button':'div'
 return `<${tag} class="line ${!bit?'':sign==='+'?'add':'del'}" ${tag==='button'?'data-a="pick:'+bit+'" aria-pressed="'+!!(picked&bit)+'"':''}><i>${n+i}</i><b>${sign}</b><span>${esc(text)}</span><small>${edit&&bit?(picked&bit?(mask&bit?'✓ Picked':'Picked'):mask&bit?'Staged':'') :''}</small></${tag}>`
 }).join('')+'</div>'
 }
 return row(['Unified','Split'].map(x=>btn(x,'mode:'+x,mode===x?'chosen':'ghost')).join('')+(edit?btn((picked&&(picked&mask)===picked?'Unstage':'Stage')+' lines','lines','',!picked)+btn('Discard lines','line','ghost',!picked):''))+
 (edit?'<small>Space picks a line · Shift + ↑ ↓ extends · S toggles staging</small>':'')+
 data.map((rows,i)=>{
 const bits=rows.reduce((sum,[,bit])=>sum|(bit||0),0),n=i?32:12
 return '<div class="hunk tools strip"><code class="grow">@@ −'+n+' +'+n+' @@</code>'+(edit&&bits?btn((bits&mask)===bits?'Unstage hunk':'Stage hunk','toggle:'+bits)+btn('Discard','hunk:'+i,'ghost'):'')+'</div>'+(split?'<div class="split">'+lines(rows,1,n)+lines(rows,2,n)+'</div>':lines(rows,0,n))
 }).join('')
}
