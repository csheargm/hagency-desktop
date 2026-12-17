#!/usr/bin/env python3
"""Welcome-card connect feedback, 300ms fast-failure hold, and specific connect errors.

Evaluates the shipped bundle in the pinned Splash VM, in EN and zh-CN. Verifies
the !H.ready welcome button state, top notice/heading feedback, 300ms minimum
visible feedback on fast failure, immediate release on native_resume_missing or
success, and dedicated error copy for hosting/Matrix auth/issuer failures.
"""
import argparse, json, subprocess
from pathlib import Path
from check_full_bundle import APP, fixture

# A first connect saves the onboarding draft (A.save writes it through fs).
FS = 'let fs_writes = []\nlet fs={exists:fn(path){return false} read:fn(path){return "{}"} write:fn(path,data){fs_writes.push(path) return true}}\n'

SETUP = '''
let H = mod.hagency let A = mod.connect_feedback_actions let host = mod.connect_feedback_host
let calls = [] let replies = [] let delays = [] let redraws = 0
host.request = fn(service, args, done){ calls.push({service:service args:args}) replies.push(done) }
start_timeout = fn(delay, done){ delays.push({delay:delay done:done}) }
let notice_state = {text:"" visible:false}
let head_renders = 0
let ui = {
    heading:{set_visible:fn(v){} render:fn(){head_renders = head_renders + 1}}
    navigation:{set_visible:fn(v){} render:fn(){}}
    page_bar:{render:fn(){}}
    alert_layer:{render:fn(){}}
    notice:{set_text:fn(t){notice_state.text = t} set_visible:fn(v){notice_state.visible = v}}
    content:{remember_scroll:fn(k){} reset_scroll:fn(){} restore_scroll:fn(k){} body:{page:{render:fn(){}}}}
}
let orig_redraw = A.redraw
A.redraw = fn(){ redraws = redraws + 1 let nt = A.notice_text() notice_state.text = nt notice_state.visible = nt != "" && (!H.busy || A.connect_pending()) && !A.settings_retained() && !A.notice_inline() && !A.sub_page() }
let find = fn(value, id){
    if !value.is_object(){return nil}
    for i key child in value {
        if key.to_string() == id {return child}
        let found = find(child, id)
        if found != nil {return found}
    }
    return nil
}
let render_welcome = fn(){
    return View{@@WELCOME@@
@@HEADING@@
@@NOTICE@@}
}
H.ready = false H.busy = false H.needs_signin = false H.notice = "" H.page = "overview"
H.connecting = false H.connect_hold = false H.connect_seq = 0
let connecting_label = A.t("Connecting…", "正在连接…")
let connect_label = A.t("Connect with my account", "使用当前账号连接")
let generic_fallback = A.error_text("totally_unknown_error_code_xyz")
'''

CASES = {
    'initial_and_inflight_dedup': '''
let v0 = render_welcome()
let b0 = find(v0, "retry")
assert(b0 != nil && b0.enabled && b0.text == connect_label)
assert(!find(v0, "activity").visible && find(v0, "refresh").enabled)
assert(!find(v0, "notice").visible)

// Start connecting: retry disabled, connecting copy on button & notice, spinner visible, refresh disabled.
A.connect()
assert(calls.len() == 1 && calls[0].service == "hagency.session")
assert(delays.len() == 1 && delays[0].delay == 0.3)
assert(A.connect_pending())
assert(notice_state.visible && notice_state.text == connecting_label)
let v1 = render_welcome()
let b1 = find(v1, "retry")
assert(!b1.enabled && b1.text == connecting_label)
assert(find(v1, "activity").visible && !find(v1, "refresh").enabled)
assert(find(v1, "notice").visible && find(v1, "notice").text == connecting_label)

// Duplicate clicks during in-flight request must not issue another RPC.
A.connect()
assert(calls.len() == 1)
''',
    'fast_failure_holds_300ms_then_shows_daemon_error': '''
H.notice = "stale previous error"
A.connect()
assert(calls.len() == 1 && delays.len() == 1 && delays[0].delay == 0.3)
assert(notice_state.visible && notice_state.text == connecting_label)

// Fast <1ms failure: connecting becomes false, but 300ms hold keeps connecting UI visible & button disabled.
replies[0]({is_ok:false error:"owner_daemon_unavailable"})
assert(!H.busy && !H.connecting && H.connect_hold && A.connect_pending())
assert(notice_state.visible && notice_state.text == connecting_label)
let v_hold = render_welcome()
assert(!find(v_hold, "retry").enabled && find(v_hold, "retry").text == connecting_label)
assert(find(v_hold, "activity").visible && !find(v_hold, "refresh").enabled)
assert(find(v_hold, "notice").visible && find(v_hold, "notice").text == connecting_label)
A.connect()
assert(calls.len() == 1)

// Firing the 300ms timer releases hold and reveals specific owner_daemon_unavailable guidance.
delays[0].done()
assert(!H.connect_hold && !A.connect_pending())
let expected = A.t("The Hagency hosting service on this computer isn’t running. Click Hosting at the top right to start it, then try again.", "这台电脑上的 Hagency 托管服务未运行。请点击右上角「资源托管」启动服务后重试。")
assert(expected != generic_fallback)
assert(notice_state.visible && notice_state.text == expected)
let v_after = render_welcome()
assert(find(v_after, "retry").enabled && find(v_after, "retry").text == connect_label)
assert(!find(v_after, "activity").visible && find(v_after, "refresh").enabled)
assert(find(v_after, "notice").visible && find(v_after, "notice").text == expected)
''',
    'specific_error_mappings': '''
let checks = [
    ["owner_daemon_unavailable", A.t("The Hagency hosting service on this computer isn’t running. Click Hosting at the top right to start it, then try again.", "这台电脑上的 Hagency 托管服务未运行。请点击右上角「资源托管」启动服务后重试。")],
    ["owner_daemon_management_required", A.t("The Hagency hosting service on this computer isn’t running. Click Hosting at the top right to start it, then try again.", "这台电脑上的 Hagency 托管服务未运行。请点击右上角「资源托管」启动服务后重试。")],
    ["matrix_authorization_unavailable", A.t("Couldn’t verify your current Matrix session with the server. Check your network connection and try again.", "暂时无法向 Matrix 服务器验证当前登录会话。请检查网络连接后重试。")],
    ["matrix_authorization_required", A.t("Your Matrix sign-in needs to be refreshed. Sign in again, then reconnect Hagency.", "当前 Matrix 登录状态已失效，请重新登录账号后再连接 Hagency。")],
    ["matrix_oauth_sign_in_required", A.t("Your Matrix sign-in needs to be refreshed. Sign in again, then reconnect Hagency.", "当前 Matrix 登录状态已失效，请重新登录账号后再连接 Hagency。")],
    ["matrix_sign_in_required", A.t("Your Matrix sign-in needs to be refreshed. Sign in again, then reconnect Hagency.", "当前 Matrix 登录状态已失效，请重新登录账号后再连接 Hagency。")],
    ["unsupported_hagency_issuer", A.t("This Matrix server’s authentication service is not configured for Hagency.", "当前 Matrix 服务器的认证服务尚未适配 Hagency。")],
]
for pair in checks {
    let text = A.error_text(pair[0])
    assert(text == pair[1] && text != generic_fallback)
}
''',
    'native_resume_missing_clears_hold_immediately': '''
A.connect()
assert(H.connect_hold && A.connect_pending())
replies[0]({is_ok:false error:"native_resume_missing"})
assert(H.needs_signin && !H.busy && !H.connecting && !H.connect_hold && !A.connect_pending())
let v = render_welcome()
let s = find(v, "signin_again")
assert(s != nil && s.enabled)
assert(find(v, "retry") == nil)
assert(find(v, "notice").visible && find(v, "notice").text == A.t("A fresh sign-in is needed for Hagency.", "Hagency 需要重新登录。"))
''',
    'first_run_opens_the_agent_dialog_while_the_page_loads': '''
A.open_accounts = fn(){}
A.adm_pending_load = fn(){}
H.restored = true
A.connect()
replies[0]({is_ok:true data:{protocol:"hagency-management-v1" account:"@owner:example.org" features:[]}})
// The page refresh is still reading: it holds the shared busy lock.
assert(H.busy && H.entry_role == "manager" && !H.entry_choosing)
let opened = []
for c in calls { if c.service == "hagency.navigation.open" {opened.push(c)} }
assert(opened.len() == 1 && opened[0].args.destination == "first_local_agent")
assert(fs_writes.len() == 1 && fs_writes[0] == "onboarding-v1.json")
''',
    'connect_success_clears_hold_at_0ms_and_timer_is_noop': '''
A.refresh = fn(){}
A.open_accounts = fn(){}
A.adm_pending_load = fn(){}
A.pool_dels_load = fn(){}
A.my_hidden_load = fn(){}
H.restored = true
A.connect()
assert(delays.len() == 1)
replies[0]({is_ok:true data:{protocol:"hagency-management-v1" account:"@owner:example.org" features:[]}})
assert(H.ready && !H.busy && !H.connecting && !H.connect_hold && !A.connect_pending())
// First run: the Agent manager workspace is chosen and saved, no chooser.
assert(H.entry_role == "manager" && !H.entry_choosing && fs_writes.len() == 1 && fs_writes[0] == "onboarding-v1.json")
let before_redraws = redraws
delays[0].done()
assert(redraws == before_redraws && H.ready && !H.connect_hold)
''',
}


def main():
    p = argparse.ArgumentParser()
    p.add_argument('vm', type=Path)
    p.add_argument('--output', type=Path, required=True)
    a = p.parse_args()
    a.output.mkdir(parents=True, exist_ok=True)
    s = (APP / 'bundle/main.splash').read_text()
    w_start = s.index('    if H.needs_signin {', s.index('A.render_page = fn('))
    welcome = s[w_start:s.index('    } else {', w_start)] + '    }'
    h_start = s.index('        if !H.ready || H.entry_role=="" || H.entry_choosing || mod.widgets.RINX_TEXT_SCALE>1.2 {')
    heading = s[h_start:s.index('        }}\n    }}', h_start) + len('        }}')]
    n_start = s.index('    notice := mod.widgets.HagencyHint{')
    notice = s[n_start:s.index('\n', n_start)]
    setup = SETUP.replace('@@WELCOME@@', welcome).replace('@@HEADING@@', heading).replace('@@NOTICE@@', notice)
    results = []
    for language in ['en', 'zh-CN']:
        prefix = fixture(FS + s + '\nmod.connect_feedback_actions=A\nmod.connect_feedback_host=host\n', language)
        for name, case in CASES.items():
            script = a.output / f'{language}-{name}.splash'
            script.write_text(prefix + setup + case + '\ntrue\n')
            r = subprocess.run([str(a.vm.resolve()), 'eval', str(script)], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            script.with_suffix('.log').write_text(r.stdout)
            results.append({'case': name, 'language': language, 'passed': r.returncode == 0})
    (a.output / 'report.json').write_text(json.dumps({'checks': results}, indent=2) + '\n')
    print(json.dumps({'passed': sum(r['passed'] for r in results), 'total': len(results), 'failed': [r for r in results if not r['passed']]}))
    raise SystemExit(not all(r['passed'] for r in results))


if __name__ == '__main__':
    main()
