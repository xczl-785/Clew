import {newFixture} from '../../desktop/test/e2e/fixture.mjs';
import {writeFile, mkdir} from 'node:fs/promises';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import path from 'node:path';
const backend=process.argv[2], out=process.argv[3];
if(!backend||!out)throw Error('usage: serve-loopback-fixture.mjs BACKEND PATH_TO_TEMP_JSON');
const question='Review this workspace.\n请检查这个项目。';
const answer='The project is ready to review.\n\n```rust\nfn main() { println!("Hello"); }\n```';
const f=await newFixture({
  scriptTurn({user,msgs,emit}) {
    const rootPrompt = "QA: ask a child to review one fixture.";
    const childPrompt = "QA child: return the fixture review.";
    if (msgs.some((m) => m.role === "user" && JSON.stringify(m.content).includes(childPrompt))) {
      emit({role:"assistant",content:"The child examined the fixture."},"stop");
      return true;
    }
    if (msgs.some((m) => m.role === "user" && m.content === rootPrompt)) {
      const called = (name) => msgs.filter((m) => m.tool_calls?.some((c) => c.function.name === name)).length;
      const tool = (name, args) => emit({tool_calls:[{index:0,id:"rune-child-"+name+"-"+called(name),
        type:"function",function:{name,arguments:JSON.stringify(args)}}]},"tool_calls");
      const completion = msgs.some((m) => m.role === "user" && m.content.startsWith("[Collaboration input;") && m.content.includes('"kind":"result"'));
      if (!called("spawn_agent")) tool("spawn_agent", {task_name:"Fixture reviewer",message:childPrompt,fork_turns:"none"});
      else if (!completion && called("wait_agent") < 3) tool("wait_agent", {timeout_ms:10000});
      else emit({role:"assistant",content:"The fixture review returned."},"stop");
      return true;
    }
    if(user!==question) return false;
    emit({role:"assistant",content:answer},"stop");
    return true;
  },
  scriptTitle({emit}) {emit({role:'assistant',content:'Workspace file review'},'stop');return true;}
});
async function seed() {
  await mkdir(path.join(f.repo,'src'));
  await writeFile(path.join(f.repo,'src/main.rs'),'fn old() {}\n');
  await writeFile(path.join(f.repo,'README.md'),'# Fixture\n');
  f.git('add','src/main.rs','README.md');
  f.git('-c','user.name=Clew QA','-c','user.email=qa@example.invalid','commit','-m','Fixture sources');
  await writeFile(path.join(f.repo,'src/main.rs'),'fn main() {}\n');
  const app=spawn(backend,['app-server','--stdio','--repo',f.repo],{cwd:f.repo,env:f.env,stdio:['pipe','pipe','inherit']});
  const send=(id,command)=>app.stdin.write(JSON.stringify({id,command})+'\n');
  send(1,{method:'hello_identity',version:1});
  const frames=createInterface({input:app.stdout});
  let started=false, done=false;
  for await (const line of frames){
    const f=JSON.parse(line);
    if(f.kind==='response'&&!started&&f.id===1&&f.result.Ok){started=true;send(2,{method:'start',input_id:'boot-rune-1',text:question,desktop_user:true});}
    if(f.kind==='event'&&f.event.type==='turn_result'){
      if(f.event.outcome!=='completed')throw Error(JSON.stringify(f.event));
      done=true;send(3,{method:'close'});
    }
  }
  if(!done)throw Error('no completed seed turn');
}
try {
  await writeFile(path.join(f.home, ".clew", "settings.json"),
    JSON.stringify({schema_version:1,ui:{language:"en"}}));
  await seed();
  await writeFile(out,JSON.stringify({repo:f.repo,env:{...f.env,CLEW_RUNE_BACKEND:backend}},null,2)+'\n');
  process.stdout.write('Live loopback fixture ready.\n');
  await new Promise(r=>{process.once('SIGINT',r);process.once('SIGTERM',r);});
} finally {await f.clean();}
