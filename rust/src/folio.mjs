// One process per terminal. The parent app owns validation and all state.
// Each tool call becomes <uuid>.in in this folder; Folio answers with <uuid>.out.
import {createInterface} from 'node:readline'
import {readFile,writeFile,rename,unlink} from 'node:fs/promises'
import {fileURLToPath} from 'node:url'
import {randomUUID} from 'node:crypto'
import {setTimeout as wait} from 'node:timers/promises'
const dir=fileURLToPath(new URL('.',import.meta.url))
const tools=[
 {name:'canvas',description:'Folio live board. Empty input lists nodes [id,type,x,y,w,h,caption,strokes] and links. id reads detail, image:true returns preview. Batch ops as arrays: ["note",text,x,y], ["sketch",x,y,w,h], ["draw",id,[x,y,x,y,...]], ["rect",id,x,y,w,h], ["image",projectRelativeFile,x,y], ["move",id,x,y], ["size",id,w,h], ["text",id,text], ["link",a,b], ["unlink",a,b], ["remove",id]. Negative IDs reference new items in order (-1 first). Drawing coordinates are local. One call applies completely or not at all (1-96 ops, at most 48 new items, 24 removals, 4 images) and the user sees it as one undoable edit. Other terminals are read-only. No other terminal content. Needs canvas access, which the user turns on per terminal.',inputSchema:{type:'object',properties:{id:{type:'integer'},image:{type:'boolean'},offset:{type:'integer'},ops:{type:'array',maxItems:96,items:{type:'array',items:{}}}},additionalProperties:false}},
 {name:'terminals',description:'Agent terminals linked to yours on the Folio board (your teammates). Empty input lists them as [id,name,provider,role,status,link] plus your outbox: recent messages you sent as [message,to,state,secondsAgo]. {id} returns that terminal\'s visible screen as text, to see what it is doing or what it answered. Only agents linked to you by the user are visible; shells and unlinked panes never are. The user sees each read on the board.',inputSchema:{type:'object',properties:{id:{type:'integer'}},additionalProperties:false}},
 {name:'message',description:'Send a message to a linked agent terminal (ids from the terminals tool), for example to hand off a plan or report a review. The user approves, edits or declines every message on the board first; once approved Folio types it into that agent\'s prompt when it is ready. Returns right away with the queue state; it is not a reply. Check their screen or your outbox later with the terminals tool. Keep it self-contained: up to 4000 characters, one message every 3 seconds, at most 3 waiting for the user.',inputSchema:{type:'object',properties:{to:{type:'integer'},text:{type:'string',maxLength:4000}},required:['to','text'],additionalProperties:false}}
]
const json=(id,result)=>console.log(JSON.stringify({jsonrpc:'2.0',id,result}))
const err=(id,code,message)=>console.log(JSON.stringify({jsonrpc:'2.0',id,error:{code,message}}))
const text=(s,error=false)=>({content:[{type:'text',text:s}],isError:error})
async function call(name,args){
 if(name==='canvas'&&args?.ops!==undefined&&(!Array.isArray(args.ops)||args.ops.length<1||args.ops.length>96||!args.ops.every(Array.isArray)))return text('ops must be 1..96 operation arrays',true)
 if(name==='message'&&(typeof args?.text!=='string'||!Number.isInteger(args?.to)))return text('message needs to (a terminal id) and text',true)
 const path=dir+randomUUID()
 const bytes=JSON.stringify({...(args??{}),tool:name})
 if(bytes.length>128000)return text('Batch too large',true)
 await writeFile(path+'.tmp',bytes)
 await rename(path+'.tmp',path+'.in')
 try{
 for(let i=0;i<200;i++){
 await wait(60)
 let raw
 try{raw=await readFile(path+'.out','utf8')}catch(e){if(e.code==='ENOENT')continue;throw e}
 const answer=JSON.parse(raw)
 if(answer.error)return text(answer.error,true)
 if(answer.png)return {content:[{type:'image',mimeType:'image/png',data:answer.png}]}
 if(typeof answer.screen==='string')return text(`${answer.name} (terminal ${answer.id}) screen:\n${answer.screen}`)
 return text(raw)
 }
 return text(name==='canvas'?'Folio did not respond. Check canvas access before retrying.':'Folio did not respond. Is this terminal on the open Folio board?',true)
 }finally{await Promise.allSettled([unlink(path+'.out'),unlink(path+'.in')])}
}
for await(const line of createInterface({input:process.stdin,crlfDelay:Infinity})){
 let id
 try{
 const request=JSON.parse(line);id=request.id
 if(id===undefined)continue
 switch(request.method){
 case 'initialize':json(id,{protocolVersion:['2024-11-05','2025-03-26','2025-06-18','2025-11-25'].includes(request.params?.protocolVersion)?request.params.protocolVersion:'2025-06-18',capabilities:{tools:{}},serverInfo:{name:'folio',version:'1.2.0'}});break
 case 'ping':json(id,{});break
 case 'tools/list':json(id,{tools});break
 case 'tools/call':if(!tools.some(t=>t.name===request.params?.name))err(id,-32602,'Unknown tool');else json(id,await call(request.params.name,request.params.arguments));break
 default:err(id,-32601,'Unknown method')
 }
 }catch(e){err(id??null,-32603,String(e.message))}
}
