#!/usr/bin/env python3
"""A renamed pool shows its new name on This Computer without reloading the pools (#369).

Evaluates the shipped bundle in the pinned Splash VM, in EN/CN. The rename reply
reopens the pool, and its detail read updates the cached pool row that This
Computer and Requests list. Native replies are fixtures; no pixels are checked.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

SETUP='''
let H=mod.hagency let A=mod.pool_rename_actions
let calls=[] let replies=[]
host.request=fn(service,args,done){calls.push({service:service args:args}) replies.push(done)}
A.redraw=fn(){return nil}
A.save=fn(){return true}
A.acknowledge=fn(id){return nil}
A.pool_info_load=fn(id){return nil}
H.ready=true H.needs_signin=false H.command=nil H.busy=false H.reading=false H.notice=""
H.owner.poolsReady=true
H.resources=[{id:"pool_a" model:"gpt-5" localName:{name:"Old name" revision:1}} {id:"pool_b" model:"claude" localName:{name:"Other" revision:4}}]
let answer=fn(index,data){replies[index]({is_ok:true data:data})}
let page=fn(resource){return {protocol:"hagency-management-v1" resource:resource choices:[] editing:{allowed:false}}}
let detail=fn(id,name,revision){return page({id:id model:"gpt-5" localName:{name:name revision:revision}})}
let titles=fn(){let out=[] for row in H.resources {out.push(A.resource_title(row))} return out}
'''
CASES={
    'rename_reply_updates_cached_row':'''H.page="resource_detail" H.resource_id="pool_a" H.resource_detail=detail("pool_a","Old name",1)
H.command={service:"hagency.resources.rename" args:{commandId:"original" resourceId:"pool_a" expectedNameRevision:1 name:"New name"}}
A.retry_command()
assert(calls[0].service=="hagency.resources.rename")
answer(0,{resourceId:"pool_a"})
assert(H.command==nil && calls[1].service=="hagency.resources.get" && calls[1].args.id=="pool_a")
answer(1,detail("pool_a","New name",2))
let t=titles() assert(t[0]=="New name" && t[1]=="Other" && H.resources[0].localName.revision==2)''',
    'this_computer_reuses_list_with_new_name':'''H.page="resource_detail" H.resource_id="pool_a" A.open_resource("pool_a") answer(0,detail("pool_a","New name",2))
H.session={account:"@owner:test" device:"device" features:[]} H.busy=false A.dev_open("pool_device",nil)
let lists=0 for c in calls {if c.service=="hagency.resources.list" {lists=lists+1}} assert(lists==0)
assert(titles()[0]=="New name")''',
    'cleared_name_falls_back_to_model':'A.open_resource("pool_a") answer(0,detail("pool_a","",3)) assert(titles()[0]=="gpt-5")',
    'other_pool_rows_are_untouched':'A.open_resource("pool_b") answer(0,page({id:"pool_b" model:"claude" localName:{name:"Renamed b" revision:5}})) let t=titles() assert(t[0]=="Old name" && t[1]=="Renamed b")',
    'mismatched_reply_is_not_applied':'A.open_resource("pool_a") answer(0,detail("pool_b","Wrong",9)) let t=titles() assert(t[0]=="Old name" && t[1]=="Other")',
    'unnamed_detail_keeps_row':'A.open_resource("pool_a") answer(0,page({id:"pool_a" model:"gpt-5"})) assert(titles()[0]=="Old name")',
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    results=[]
    for language in ['en','zh-CN']:
        prefix=fixture(source+'\nmod.pool_rename_actions=A\n',language)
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
