#!/usr/bin/env python3
"""An invalid pool name stays on the rename form with what was typed (#356).

Evaluates the shipped bundle and its actual pool-detail subtree in the pinned
Splash VM, in EN/CN. A name the host would refuse is caught before sending; if
the host refuses one anyway, nothing was stored, so the pool stays on screen,
the form keeps the input and no "result remains saved" notice is raised.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import fixture,APP

SETUP='''
let H=mod.hagency
let A=mod.name_check_actions
A.redraw=fn(){return nil}
A.save=fn(){return true}
let acks=[]
A.acknowledge=fn(id){acks.push(id)}
let sent=[]
A.submit=fn(service,args){sent.push({service:service args:args})}
H.busy=false H.command=nil H.notice=""
H.session={account:"@owner:test" features:[]}
H.page="resource_detail" H.resource_id="resource_original"
H.resource_detail={protocol:"hagency-management-v1" choices:[] editing:{allowed:false reason:"contribution_history_not_proven"} resource:{id:"resource_original" model:"Exact model" framework:"codex" reasoning:nil capabilities:["coding"] published:true budget:{remainingTokens:100 pool:{ceiling:100 committed:0 period:"monthly"}} usage:{spent:nil spend_period_key:nil} localName:{name:"Local original" revision:3}}}
let refusal=A.name_error("invalid_management_arguments")
let ids=[] let texts=[]
let visit=fn(node){if !node.is_object(){return} for i key child in node {let k=key.to_string() if k=="resource_name_input" || k=="resource_name_error" || k=="resource_retry" {ids.push(k)} let {text=""}=child if text!="" {texts.push(text)} visit(child)}}
let has_id=fn(id){for k in ids {if k==id {return true}} return false}
let has_text=fn(t){for k in texts {if k==t {return true}} return false}
'''
LONG='x'*84
CJK80='名'*80
CASES={
'too_long_stays_on_form':f'''A.edit_resource_name() H.resource_name_draft.name="{LONG}"
A.review_resource_name() if H.resource_name_mode=="review" {{A.submit_resource_name()}}
assert(sent.len()==0 && H.resource_name_mode=="edit" && H.resource_name_draft.name=="{LONG}")
assert(H.resource_name_draft.error==refusal && H.resource_detail!=nil && H.notice=="" && acks.len()==0)''',
'eighty_characters_of_any_width_are_sent':f'''A.edit_resource_name() H.resource_name_draft.name="  {CJK80}  "
A.review_resource_name() assert(H.resource_name_mode=="review" && H.resource_name_draft.error=="")
A.submit_resource_name() assert(sent.len()==1 && sent[0].args.name=="{CJK80}")''',
'two_lines_stay_on_form':'''A.edit_resource_name() H.resource_name_draft.name="one\\ntwo"
A.review_resource_name() assert(sent.len()==0 && H.resource_name_mode=="edit" && H.resource_name_draft.error==refusal)''',
'control_and_separator_characters_stay_on_form':'''let bad=["a\x07b","a\x7fb","a\u0085b","a\u2028b","a\u2029b","a\x1bb"]
for name in bad {assert(!A.resource_name_valid(name))}
for name in ["名前 · Pool","café","a–b"] {assert(A.resource_name_valid(name))}
A.edit_resource_name() H.resource_name_draft.name="one\u2028two"
A.review_resource_name() assert(sent.len()==0 && H.resource_name_mode=="edit" && H.resource_name_draft.error==refusal)''',
'typing_clears_the_error':f'''A.edit_resource_name() H.resource_name_draft.name="{LONG}" A.review_resource_name()
A.resource_name_typed(H.resource_name_draft,"Short") assert(H.resource_name_draft.error=="" && H.resource_name_draft.name=="Short")
A.review_resource_name() assert(H.resource_name_mode=="review")''',
'host_refusal_keeps_pool_and_form':'''A.edit_resource_name() H.resource_name_draft.name="Requested"
H.resource_name_mode="review"
H.command={service:"hagency.resources.rename" args:{commandId:"original_command" resourceId:"resource_original" expectedNameRevision:3 name:"Requested"}}
host.request=fn(service,args,done){done({is_ok:false error:"invalid_management_arguments"})}
A.retry_command()
assert(H.command==nil && acks.len()==0 && H.notice=="" && !H.busy)
assert(H.resource_detail!=nil && H.resource_name_mode=="edit" && H.resource_name_draft.name=="Requested" && H.resource_name_draft.error==refusal)''',
'stale_name_is_still_acknowledged':'''A.edit_resource_name()
H.command={service:"hagency.resources.rename" args:{commandId:"original_command" resourceId:"resource_original" expectedNameRevision:3 name:"Requested"}}
host.request=fn(service,args,done){done({is_ok:false error:"management_resource_name_changed"})}
A.retry_command()
assert(H.command==nil && acks.len()==1 && acks[0]=="original_command")
assert(H.resource_detail!=nil && H.resource_name_mode=="" && H.notice==A.name_error("management_resource_name_changed"))''',
'unknown_outcome_still_rereads':'''A.edit_resource_name()
let command={service:"hagency.resources.rename" args:{commandId:"original_command" resourceId:"resource_original" expectedNameRevision:3 name:"Requested"}}
H.command=command
host.request=fn(service,args,done){done({is_ok:false error:"management_outcome_unknown"})}
A.retry_command()
assert(H.command==command && acks.len()==0 && H.resource_detail==nil)''',
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    start=source.index('        if H.page == "resource_detail" {View{')
    section=source[start:source.index('\n        if H.page ==',start)]
    CASES['form_shows_error_inline']=f'''A.edit_resource_name() H.resource_name_draft.name="{LONG}" A.review_resource_name()
let root=View{{{section}}} visit(root)
assert(has_id("resource_name_input") && has_id("resource_name_error") && !has_id("resource_retry") && has_text(refusal))
assert(!has_text(A.t("Couldn’t load this pool","暂时无法读取此资源池")))
A.resource_name_typed(H.resource_name_draft,"Short") ids=[] texts=[] root=View{{{section}}} visit(root)
assert(has_id("resource_name_input") && !has_id("resource_name_error"))'''
    results=[]
    for language in ['en','zh-CN']:
        prefix=fixture(source+'\nmod.name_check_actions=A\nmod.name_check_host=host\n',language)+'\nlet host=mod.name_check_host\n'
        for name,case in CASES.items():
            script=a.output/f'{language}-{name}.splash'
            script.write_text(prefix+SETUP+case+'\ntrue\n')
            r=subprocess.run([str(a.vm.resolve()),'eval',str(script)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            script.with_suffix('.log').write_text(r.stdout)
            results.append({'case':name,'language':language,'passed':r.returncode==0})
    (a.output/'report.json').write_text(json.dumps({'checks':results},indent=2)+'\n')
    print(json.dumps({'passed':sum(r['passed'] for r in results),'total':len(results),'failed':[r for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))
if __name__=='__main__':main()
