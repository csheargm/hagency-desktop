#!/usr/bin/env python3
"""The compact top bar keeps refresh pressable while a read-only load runs (#357).

Evaluates the shipped bundle in the pinned Splash VM, in EN/CN, and the actual
refresh slot extracted from it. A read can be dropped with refresh while its own
spinner shows beside it; a write or a pending command still shows only the slot's
spinner. No native pixels are checked.
"""
import argparse,json,subprocess
from pathlib import Path
from check_full_bundle import APP,fixture

SETUP='''
let H=mod.hagency let A=mod.refresh_read_actions
let calls=[] let replies=[]
host.request=fn(service,args,done){calls.push(service) replies.push(done)}
A.redraw=fn(){return nil}
let refreshed=0
A.refresh=fn(){refreshed=refreshed+1}
H.ready=true H.needs_signin=false H.command=nil H.busy=false H.reading=false
let find=fn(value,id){
    if !value.is_object(){return nil}
    for i key child in value {
        if key.to_string()==id {return child}
        let found=find(child,id)
        if found!=nil {return found}
    }
    return nil
}
let slot=fn(){return SLOT}
'''
CASES={
    'idle_shows_refresh':'let s=slot() assert(find(s,"refresh").visible && find(s,"refresh").enabled && !find(s,"activity").visible && !find(s,"read_activity").visible)',
    'read_only_load_keeps_refresh':'A.sub_read("hagency.resources.list",{},fn(d){},fn(e){}) assert(H.busy && H.reading && calls.len()==1) let s=slot() assert(find(s,"refresh").visible && find(s,"refresh").enabled && !find(s,"activity").visible && find(s,"read_activity").visible)',
    'refresh_drops_the_read':'let applied=[] A.sub_read("hagency.resources.list",{},fn(d){applied.push(d)},fn(e){}) find(slot(),"refresh").on_click() assert(!H.busy && !H.reading && refreshed==1) assert(!find(slot(),"read_activity").visible) replies[0]({is_ok:true data:{}}) assert(applied.len()==0)',
    'write_shows_spinner_only':'A.sub_read("hagency.intent.new",{},fn(d){},fn(e){}) assert(H.busy && !H.reading) let s=slot() assert(!find(s,"refresh").visible && !find(s,"refresh").enabled && find(s,"activity").visible && !find(s,"read_activity").visible)',
    'pending_command_shows_spinner_only':'H.busy=true H.reading=true H.command={commandId:"original"} let s=slot() assert(!find(s,"refresh").visible && find(s,"activity").visible && !find(s,"read_activity").visible) find(s,"refresh").on_click() assert(H.busy && H.command.commandId=="original")',
}

def main():
    p=argparse.ArgumentParser();p.add_argument('vm',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    source=(APP/'bundle/main.splash').read_text()
    start=source.index('                read_activity_slot := View{')
    end=source.index('\n                }\n',source.index('                refresh_slot := View{',start))+len('\n                }')
    slot='View{\n'+source[start:end]+'\n}'
    assert 'refresh := ' in slot and 'activity := ' in slot and 'read_activity := ' in slot
    results=[]
    for language in ['en','zh-CN']:
        prefix=fixture(source+'\nmod.refresh_read_actions=A\n',language)
        for name,case in CASES.items():
            script=a.output/f'{language}-{name}.splash'
            script.write_text(prefix+SETUP.replace('SLOT',slot)+case+'\ntrue\n')
            r=subprocess.run([str(a.vm.resolve()),'eval',str(script)],text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            script.with_suffix('.log').write_text(r.stdout)
            results.append({'case':name,'language':language,'passed':r.returncode==0})
    (a.output/'report.json').write_text(json.dumps({'checks':results},indent=2)+'\n')
    print(json.dumps({'passed':sum(r['passed'] for r in results),'total':len(results),'failed':[r for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))
if __name__=='__main__':main()
