"""Exercise locale extension and build-time rejection in disposable resource copies.
Run after cargo check; Python is needed only for developer validation.
"""
from pathlib import Path
import json,os,shutil,subprocess,tempfile
root=Path(__file__).resolve().parents[1]
executables=list((root/'target'/'debug'/'build').glob('codebase-agent-*/build-script-build.exe'))+list((root/'target'/'debug'/'build').glob('codebase-agent-*/build-script-build'))
if not executables:raise SystemExit('Run cargo check before this validation.')
builder=max(executables,key=lambda path:path.stat().st_mtime).resolve()
def run_case(name,edit,success):
 with tempfile.TemporaryDirectory(prefix='codebase-locales-') as temporary:
  case=Path(temporary);shutil.copytree(root/'locales',case/'locales');(case/'out').mkdir();edit(case)
  env=os.environ.copy();env.update(OUT_DIR=str(case/'out'),CARGO_MANIFEST_DIR=str(case))
  result=subprocess.run([str(builder)],cwd=case,env=env,capture_output=True,text=True,encoding='utf-8',errors='replace')
  assert (result.returncode==0)==success,(name,result.stderr[-2000:])
  if success:assert '("fr", vec![' in (case/'out'/'messages.rs').read_text(encoding='utf-8')
  print('PASS',name)
def add_language(case):
 manifest=case/'locales'/'manifest.json';entries=json.loads(manifest.read_text(encoding='utf-8'));entries.append({'id':'fr','name':'Français','language':'fr','script':'Latn','regions':['FR'],'default':True});manifest.write_text(json.dumps(entries,ensure_ascii=False),encoding='utf-8');shutil.copytree(case/'locales'/'en',case/'locales'/'fr')
def append(case,text):
 with (case/'locales'/'en'/'core.ftl').open('a',encoding='utf-8') as target:target.write('\n'+text+'\n')
def missing(case):
 p=case/'locales'/'en'/'core.ftl';s=p.read_text(encoding='utf-8');p.write_text('\n'.join(line for line in s.splitlines() if not line.startswith('settings-title =')),encoding='utf-8')
run_case('fourth language needs only registry and resource files',add_language,True)
run_case('missing translated message is rejected',missing,False)
run_case('duplicate message is rejected',lambda c:append(c,'settings-title = Duplicate'),False)
run_case('undeclared key is rejected',lambda c:append(c,'unknown-product-label = Bad'),False)
run_case('reference cycle is rejected',lambda c:append(c,'-cycle-a = { -cycle-b }\n-cycle-b = { -cycle-a }'),False)
def argument(case):
 p=case/'locales'/'en'/'core.ftl';s=p.read_text(encoding='utf-8').replace('settings-title = Settings','settings-title = { $unexpected }');p.write_text(s,encoding='utf-8')
run_case('wrong placeholder contract is rejected',argument,False)

def inherited_argument(case):
 p=case/'locales'/'en'/'core.ftl';s=p.read_text(encoding='utf-8').replace('settings-title = Settings','settings-title = { -required-argument }');p.write_text(s+'\n-required-argument = { $unexpected }\n',encoding='utf-8')
run_case('inherited term arguments are validated',inherited_argument,False)
