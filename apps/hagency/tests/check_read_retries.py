#!/usr/bin/env python3
"""My Agents reads its local Agents again on its own after a failed read (#373).

Evaluates the shipped bundle in the pinned Splash VM, in EN/CN. A failed list read
or a failed per-Agent status read is read again after 2, 4, 8, 16 and 30 seconds,
silently; only those reads repeat, and a newer list load ends older retries. Timers
and host replies are fixtures; no pixels are checked.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

SETUP='''
let H=mod.hagency let A=mod.read_retry_actions
let calls=[] let replies=[] let delays=[]
host.request=fn(service,args,done){calls.push({service:service args:args}) replies.push(done)}
start_timeout=fn(delay,done){delays.push({delay:delay done:done})}
A.redraw=fn(){return nil}
H.ready=true H.needs_signin=false H.command=nil H.busy=false H.local_list=nil
let list=fn(items){return {is_ok:true data:{protocol:"hagency-personal-settings-v1" items:items nextAfter:nil}}}
let fail={is_ok:false error:"service_unavailable"}
let running={here:true agentId:"l1" service:{state:"running"} chat:nil rooms:[]}
let last=fn(){return replies[replies.len()-1]}
let only_reads=fn(){for c in calls {assert(c.service=="hagency.personal_agents.list" || c.service=="hagency.personal_agents.status")} return true}
'''
CASES={
    'status_failure_retries_with_backoff':'''A.load_local_list()
replies[0](list([{id:"l1" displayName:"Kilo Bot" state:"active"}]))
last()(fail)
assert(H.local_list[0].local.service.state=="unknown" && A.my_local_state(H.local_list[0])==A.t("Status unavailable","状态不可用"))
let waits=[]
for i in 5 {
    assert(delays.len()==i+1) waits.push(delays[i].delay)
    delays[i].done()
    assert(calls[calls.len()-1].service=="hagency.personal_agents.status" && calls[calls.len()-1].args.id=="l1")
    last()(fail)
}
assert(waits[0]==2 && waits[1]==4 && waits[2]==8 && waits[3]==16 && waits[4]==30)
// Bounded: after the last wait it stays "Status unavailable" until refresh.
assert(delays.len()==5 && only_reads())''',
    'status_retry_recovers':'''A.load_local_list()
replies[0](list([{id:"l1" displayName:"Kilo Bot" state:"active"}]))
last()(fail) delays[0].done() last()({is_ok:true data:running})
assert(H.local_list[0].local.service.state=="running" && delays.len()==1)''',
    'list_failure_keeps_loading_and_retries':'''A.load_local_list()
replies[0](fail)
assert(H.local_list==nil && delays.len()==1 && delays[0].delay==2)
delays[0].done()
assert(calls.len()==2 && calls[1].service=="hagency.personal_agents.list" && calls[1].args.after==nil)
replies[1](list([{id:"l1" displayName:"Kilo Bot" state:"active"}]))
assert(H.local_list.len()==1 && calls[2].service=="hagency.personal_agents.status" && only_reads())''',
    'list_failure_after_last_retry_shows_empty':'''A.load_local_list() replies[0](fail)
for i in 5 {delays[i].done() last()(fail)}
assert(delays.len()==5 && H.local_list!=nil && H.local_list.len()==0)''',
    'newer_load_ends_older_retries':'''A.load_local_list()
replies[0](list([{id:"l1" displayName:"Kilo Bot" state:"active"}]))
last()(fail)
let old=delays[0]
A.load_local_list()
let before=calls.len()
old.done()
assert(calls.len()==before)
// A late reply to the older load is ignored as well.
replies[0](list([]))
assert(H.local_list[0].id=="l1")''',
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    results=[]
    for language in ['en','zh-CN']:
        prefix=fixture(source+'\nmod.read_retry_actions=A\n',language)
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
