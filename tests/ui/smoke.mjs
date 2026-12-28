// Real browser + stdio + temporary home. No live credentials, profiles or PContext processes.
import { chromium } from 'playwright-core';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const binary = process.env.PCONTEXT_TEST_BIN || path.join(root,'target/debug/pcontext');
const out = process.env.PCONTEXT_TEST_OUTPUT || path.join(root,'tests/ui/artifacts');
fs.mkdirSync(out,{recursive:true});
const browser = await chromium.launch({executablePath: process.env.CHROME_BIN || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless:true});
const results = [];
const pass = name => {results.push(name);console.log('OK',name)};

async function trial(label,run) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(),'pcontext-smoke-'));
  const env = {HOME:home, PCONTEXT_HOME:path.join(home,'.pcontext'),PATH:'/usr/bin:/bin'};
  const cmd=(...args)=>execFileSync(binary,args,{env,encoding:'utf8',timeout:15000});
  const put=(file,content)=>{const to=path.join(home,file);fs.mkdirSync(path.dirname(to),{recursive:true});fs.writeFileSync(to,content)};
  const text=file=>fs.readFileSync(path.join(home,file),'utf8');
  const ctx=await browser.newContext({viewport:{width:1160,height:760},locale:'zh-CN',acceptDownloads:false});
  const page=await ctx.newPage();
  page.setDefaultTimeout(6500);
  const faults=[];
  page.on('pageerror',e=>{faults.push(e.message);console.log('pageerror',e.message.slice(0,220))});
  page.on('console',m=>{if(m.type()==='error' && !m.text().startsWith('Failed to load resource')) faults.push(m.text().slice(0,250))});
  page.on('response',r=>{if(r.status()>=400 && r.url().includes('/api/') && !r.url().includes('/vault/items'))console.log('HTTP',r.status(),new URL(r.url()).pathname)});
  const button=(name,scope=page)=>scope.getByRole('button',{name,exact:true});
  const nav=async needle=>page.locator('.nav-btn').filter({hasText:needle}).click();
  const shot=async(name,width=1160,height=760)=>{
    await page.setViewportSize({width,height});
    await page.waitForTimeout(130);
    await page.screenshot({path:path.join(out,name+'.png'),animations:'disabled'});
    const overflow=await page.evaluate(()=>Array.from(document.querySelectorAll('body,.main,.main-wrap,.modal-panel,.harness-card,.workbench-grid,.card')).filter(el=>el.clientWidth>0 && el.scrollWidth>el.clientWidth+2 && !el.querySelector('table')).map(el=>[el.className,el.clientWidth,el.scrollWidth]));
    assert.deepEqual(overflow,[],name+' layout '+JSON.stringify(overflow));
  };
  let proc;
  const start=async(demo=false)=>{
    const launch=demo && process.env.PCONTEXT_DEMO_LAUNCHER;
    const args=demo?(launch?['--no-open']:['demo','--no-open']):['web','--port','0','--no-open'];
    proc=spawn(launch||binary,args,{env,stdio:['ignore','pipe','pipe']});
    proc.stderr.on('data',d=>console.log('daemon',String(d).slice(0,160)));
    const lines=createInterface({input:proc.stdout});
    let login;
    for await(const line of lines){
      if(line.includes('/auth?ticket=')){login=line.split(' ').at(-1);break;}
    }
    assert(login,'no login ticket');
    const base=new URL(login).origin;
    const startTime=Date.now();
    await page.goto(login,{waitUntil:'domcontentloaded'});
    await page.locator('.harness-card').first().waitFor();
    await page.locator('.dot:not(.offline)').first().waitFor();
    console.log('First console',label,Date.now()-startTime,'ms');
    const response=await ctx.request.get(login,{maxRedirects:0});
    assert.equal(response.status(),401,'launch ticket cannot be reused');
    if(!demo){
      const reuse=cmd('web','--no-open').trim().split(' ').at(-1);
      assert.equal(new URL(reuse).origin,base);
    }
    const api=async(route,body)=>{
      const r=body===undefined?await ctx.request.get(base+'/api/'+route):await ctx.request.post(base+'/api/'+route,{data:body});
      assert(r.ok(),route+' failed with '+r.status());
      return r.json();
    };
    return {base,api,proc};
  };
  try {
    await run({page,button,nav,shot,start,cmd,put,text,home,env});
    assert.deepEqual(faults,[]);
    pass(label+' has no uncaught browser errors');
  } catch(e) {
    await page.screenshot({path:path.join(out,'failure-'+label+'.png')}).catch(()=>{});
    console.error('UI at failure:',(await page.locator('body').innerText({timeout:2000}).catch(()=>'' )).slice(0,1050));
    throw e;
  } finally {
    await ctx.close();
    if(proc && proc.exitCode===null && !proc.killed){ const exit=once(proc,'exit');proc.kill('SIGTERM');await exit; }
    fs.rmSync(home,{recursive:true,force:true});
  }
}

async function empty({page,button,nav,shot,start,cmd,home}){
  const {api}=await start();
  const first=await api('overview');
  assert.equal(first.counts.scenes,3);
  assert.equal(first.counts.bindings,0);
  await shot('01-start');
  await shot('02-start-narrow',860,580);
  await shot('03-start-mobile',390,844);
  await page.setViewportSize({width:1160,height:760});
  pass('fresh HOME, one-time login, reuse, responsive setup');
  await button('写一条规则').click();
  await page.locator('#quick-rule').fill('任何生产环境数据库迁移前，必须先备份并验证回滚。');
  await page.locator('#quick-rule').press('Enter');
  await page.locator('#quick-rule').waitFor({state:'hidden'});
  assert.equal((await api('overview')).counts.methodologies,1);
  await page.locator('.toast-floating').waitFor({timeout:1200});
  await page.locator('.toast-floating').waitFor({state:'hidden',timeout:4900});
  pass('transient toast is dismissed without manual input');
  const card=page.locator('.harness-card').filter({hasText:'Codex'});
  await button('预览',card).click();
  await page.locator('.modal-panel').getByText(/必须先备份/).waitFor();
  assert(!fs.existsSync(path.join(home,'.codex/config.toml')));
  await page.keyboard.press('Escape');
  await page.locator('.modal-panel').waitFor({state:'hidden'});
  pass('Enter saves quick rule, preview does not write, Escape closes dialog');
  await button('路由诊断').click();
  const query=page.locator('[data-enter="route-submit"]');
  await query.fill('生产环境'); await query.press('Enter');
  await page.getByText(/按尚未应用/).waitFor();
  await page.getByText(/必须先备份/).first().waitFor();
  pass('dry-run routing before first attachment');
  await button('收起诊断').click();
  await button('接入此工具',card).click();
  await page.locator('.planned-changes').getByText(/AGENTS.md/).waitFor();
  await shot('03b-preview');
  await button('确认应用').click();
  await card.getByText('已同步',{exact:true}).waitFor();
  assert.equal(JSON.parse(cmd('--json','mcp','test','--binding','codex')).stdio,true);
  await button('life-admin',card).click();
  await button('应用更改',card).waitFor();
  assert(!(await api('overview')).bindings[0].scenes.includes('life-admin'));
  await button('撤销更改',card).click();
  await button('应用更改',card).waitFor({state:'hidden'});
  await button('配置',card).click();
  await page.locator('.modal-panel').waitFor();
  await page.keyboard.press('Escape');
  await page.locator('.modal-panel').waitFor({state:'hidden'});
  await shot('04-bound');
  pass('attach, MCP child process, unapplied scene and discard');
  await page.keyboard.press('Control+k');
  const search=page.locator('#context-query');
  await search.waitFor();
  await page.waitForFunction(()=>document.activeElement.id==='context-query',null,{timeout:1600});
  assert.equal(await page.evaluate(()=>document.activeElement.id),'context-query');
  await search.fill('备份');await search.press('Enter');
  await page.getByText('检索结果',{exact:true}).waitFor();
  await page.locator('.card').filter({hasText:'检索结果'}).getByText(/数据库迁移/).first().waitFor();
  await shot('05-search');
  pass('keyboard shortcut and Chinese substring search');
  await page.locator('[title="Toggle Theme"]').click();
  await button('EN').click();
  await page.reload({waitUntil:'domcontentloaded'});
  await page.locator('.theme-light .harness-card').first().waitFor();
  await page.getByText('Workspace',{exact:true}).first().waitFor();
  await shot('06-light-en');
  await shot('07-light-narrow',860,580);
  pass('language and theme survive refresh');
  await nav('Settings');
  await page.locator('#archive-file').waitFor();
  await shot('08-settings-en',1160,760);
  const ctx=page.context();
  const loginCookie=(await ctx.cookies(new URL('/api/overview',page.url()).href)).find(c=>c.httpOnly && c.path==='/api');
  assert(loginCookie);
  await ctx.clearCookies();
  await page.reload({waitUntil:'domcontentloaded'});
  const tok=page.locator('input[data-enter="session-login"]');
  await tok.fill('invalid-session');
  await tok.press('Enter');
  await page.getByText('Invalid or expired session token',{exact:true}).waitFor();
  await tok.fill(loginCookie.value);
  await tok.press('Enter');
  await page.locator('.harness-card').first().waitFor();
  pass('manual sign-in with Enter, invalid token rejected before valid login');
}
async function experienced({page,button,nav,shot,start,cmd,home,put,text,env}){
  cmd('init');
  put('.claude/CLAUDE.md','# 我的开发约定\n\n## 合并前\n正式发布前要更新变更说明，并且跑完项目的所有测试。\n');
  put('.claude.json','{"theme":"dark","mcpServers":{"existing":{"command":"echo"}}}');
  put('.codex/config.toml','# original comment\nmodel="demo"\n');
  put('.codex/AGENTS.md','## 我的规则\n请优先说明迁移风险，以及在本地可以复现的最小操作步骤。\n');
  put('.claude/skills/review/SKILL.md','---\nname: review\ndescription: 发布前检查\nmetadata:\n  owner: team\n---\n\nV1\n');
  put('.claude/skills/review/scripts/check.sh','echo IMPORTANT_FIXTURE');
  put('work/atlas/AGENTS.md','## Atlas 项目\n只修改当前项目文件。\n');
  put('work/other/AGENTS.md','## Other\n');
  put('.dsh/sessions/test/notes.jsonl',JSON.stringify({role:'user',content:'以后每次发布生产代码前必须执行完整测试并核实回滚路径。'})+'\n'+JSON.stringify({role:'user',content:'请不要记住密码：FAKEFIXTURE12345'}));
  cmd('scan','--workspace',path.join(home,'work'));
  cmd('methodology','add','--id','deploy','--title','发布质量','--body','每次发布生产代码前必须执行完整测试并确认部署环境。');
  cmd('skill','adopt','review','--scenes','coding');
  cmd('attach','claude-code','--scenes','coding');
  cmd('attach','codex','--scenes','coding');
  cmd('attach','dsh','--scenes','life-admin','--vault','ask-each-time');
  cmd('sync','--offline');
  const {api}=await start();
  const card=page.locator('.harness-card').filter({hasText:'Claude Code'});
  await card.getByText('待同步',{exact:true}).waitFor();
  await shot('10-conflict');
  await button('处理同名技能',card).click();
  await button('接管原目录').waitFor();
  await shot('11-skills');
  await button('接管原目录').click();
  await button('确认执行').click();
  await button('接管原目录').waitFor({state:'hidden'});
  assert(fs.lstatSync(path.join(home,'.claude/skills/review')).isSymbolicLink());
  assert(text('.pcontext/skills/review/scripts/check.sh').includes('IMPORTANT_FIXTURE'));
  await button('编辑').first().click();
  await page.locator('.modal-panel textarea').fill('V3 · 先完成打包，再验证产物。');
  await button('保存 Skill').click();
  await page.locator('.modal-backdrop').waitFor({state:'hidden'});
  assert(text('.codex/skills/review/SKILL.md').includes('V3'));
  assert(text('.claude/skills/review/SKILL.md').includes('V3'));
  assert(text('.pcontext/skills/review/SKILL.md').includes('owner: team'));
  await nav('工具与挂载');
  await button('一键全部同步').click();
  await page.locator('.sync-banner').waitFor({state:'hidden'});
  pass('visible skill conflict, opt-in takeover, linked edit and reapply');
  const dsh=page.locator('.harness-card').filter({hasText:'DeepSeek Harness'});
  await button('配置',dsh).click();
  assert.equal(await page.locator('.modal-panel select').first().inputValue(),'ask-each-time');
  await page.locator('.modal-panel select').first().selectOption('metadata-only');
  await page.locator('.modal-panel select').nth(1).selectOption('read-only');
  await page.keyboard.press('Escape');
  await button('配置',dsh).click();
  assert.equal(await page.locator('.modal-panel select').first().inputValue(),'ask-each-time');
  assert.equal(await page.locator('.modal-panel select').nth(1).inputValue(),'propose');
  await page.keyboard.press('Escape');
  pass('cancelling permissions leaves the previous choices intact');
  await nav('指令文件');
  await page.locator('.file-row').filter({hasText:'.codex/AGENTS.md'}).click();
  const editor=page.locator('.editor-pane textarea');
  await editor.waitFor();
  assert((await editor.inputValue()).includes('优先说明'));
  assert(!(await editor.inputValue()).includes('pcontext:start'));
  await page.locator('.editor-pane .list-row').filter({hasText:'.bak'}).first().waitFor();
  await shot('12-files');
  await editor.fill('## 我的规则\n请保留来自本机的补充说明并执行检查。');
  await button('预览 Diff').click();
  await page.locator('.diff-viewer').waitFor();
  await button('安全保存').click();
  await button('安全保存').evaluate(el=>el.blur());
  await page.waitForFunction(()=>Array.from(document.querySelectorAll('button')).some(b=>b.textContent.includes('安全保存') && b.disabled));
  assert(text('.codex/AGENTS.md').includes('pcontext:start') && text('.codex/AGENTS.md').includes('补充说明'));
  await page.locator('.file-row').filter({hasText:'pcontext-core/SKILL.md'}).click();
  await page.getByText(/此文件由工具挂载/).waitFor();
  assert(!(await button('安全保存').isVisible()));
  await page.locator('.file-row').filter({hasText:'atlas/AGENTS.md'}).click();
  await button('预览项目规则').click();
  await button('应用到此文件').waitFor();
  assert(!text('work/atlas/AGENTS.md').includes('发布质量'));
  await shot('13-project');
  await button('应用到此文件').click();
  await button('解除挂载').waitFor();
  assert(text('work/atlas/AGENTS.md').includes('发布质量'));
  assert.equal(text('work/other/AGENTS.md'),'## Other\n');
  await button('解除挂载').click();
  await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/agent-files/project') && r.ok()),button('确认解除').click()]);
  await page.locator('.project-panel').getByText('未挂载',{exact:true}).waitFor();
  assert.equal(text('work/atlas/AGENTS.md'),'## Atlas 项目\n只修改当前项目文件。\n');
  await shot('14-project-narrow',860,580);
  pass('visible attach snapshot, split editor, managed dsh and project-only rules');
  await page.locator('.file-row').filter({hasText:'other/AGENTS.md'}).click();
  await page.waitForFunction(()=>document.querySelector('textarea.code-editor')?.value.includes('Other'));
  await editor.fill('## 网页未保存的手写规则');
  put('work/other/AGENTS.md','## Other\n来自编辑器的新规则。\n');
  const [stale]=await Promise.all([
    page.waitForResponse(r=>r.url().endsWith('/api/agent-files/save')),button('安全保存').click()
  ]);
  assert.equal(stale.status(),409);
  await button('对照磁盘版本').waitFor();
  await button('对照磁盘版本').click();
  await page.locator('.diff-viewer').filter({hasText:'来自编辑器的新规则'}).waitFor();
  assert.equal(await editor.inputValue(),'## 网页未保存的手写规则');
  assert(await button('安全保存').isDisabled());
  await shot('14a-edit-conflict',860,580);
  await button('保留本地草稿').click();
  await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/agent-files/save') && r.ok()),button('安全保存').click()]);
  assert.equal(text('work/other/AGENTS.md'),'## 网页未保存的手写规则');
  await button('恢复').first().click();
  await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/agent-files/restore') && r.ok()),button('确认恢复').click()]);
  assert.equal(text('work/other/AGENTS.md'),'## Other\n来自编辑器的新规则。\n');
  pass('external edits block saving until comparison and snapshot restore reverses the change');
  await page.setViewportSize({width:1160,height:760});
  await nav('提炼收件箱');
  await page.locator('#sync-source').selectOption('dsh');
  await button('离线采集').click();
  await page.locator('.sync-report').getByText(/没有新的有效会话/).first().waitFor();
  await page.locator('#sync-rescan').check();
  const [rescan]=await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/sync') && r.ok()),button('离线采集').click()]);
  assert.equal((await rescan.json()).report.duplicates_skipped,2);
  await page.locator('.sync-report').filter({hasText:'新增 0 条待审'}).waitFor();
  assert.equal((await api('inbox')).candidates.length,2);
  await shot('14b-harvest',860,580);
  await page.setViewportSize({width:1160,height:760});
  pass('selecting a source, retrying unchanged sessions and deduplicating explicitly');
  await page.locator('details.related-entry summary').first().click();
  await shot('15-review');
  await button('保留原 ID 更新').click();
  await page.locator('details.related-entry').waitFor({state:'hidden'});
  assert(text('.pcontext/methodologies/deploy.md').includes('回滚路径'));
  pass('reviewed replacement keeps original ID');
  await button('存入保险库').click();
  await page.locator('#vault-submit').waitFor();
  await shot('16-vault-locked');
  assert((await api('inbox')).candidates.some(c=>c.is_vault_hint));
  const inputs=page.locator('.vault-pass input');
  await inputs.first().fill('test-passphrase');
  await inputs.nth(1).fill('test-passphrase');
  await inputs.nth(1).press('Enter');
  await page.locator('.modal-panel').waitFor();
  await page.keyboard.press('Escape');
  await page.locator('.modal-panel').waitFor({state:'hidden'});
  assert((await api('inbox')).candidates.some(c=>c.is_vault_hint));
  await button('锁定').click();
  await page.locator('#vault-submit').waitFor();
  assert.equal(await button('使用系统钥匙串解锁').count(),0);
  await nav('提炼收件箱');
  await button('存入保险库').click();
  await inputs.first().fill('test-passphrase');
  await inputs.first().press('Enter');
  await page.locator('.modal-panel').waitFor();
  assert.equal(await page.locator('.modal-panel select').first().inputValue(),'secret','vault hint displays actual record type');
  await page.locator('.modal-panel [placeholder="cn-identity"]').fill('demo-item');
  await page.locator('.modal-panel [placeholder="个人实名资料"]').fill('测试记录');
  await page.locator('.modal-panel .kv-row input[type=password]').first().fill('demo-value');
  await button('加密保存').click();
  await page.locator('.modal-panel').waitFor({state:'hidden'});
  await page.getByText('测试记录',{exact:true}).first().waitFor();
  assert(!(await api('inbox')).candidates.some(c=>c.is_vault_hint));
  assert.equal((await api('vault/items')).items[0].kind,'secret');
  await shot('17-vault-open');
  pass('vault hint survives lock and cancel, disappears only after encrypted save');
  const record=page.locator('.list-row').filter({hasText:'demo-item'});
  await button('编辑',record).click();
  assert.equal(await page.locator('.modal-panel select').first().inputValue(),'secret','edit displays persisted record type');
  await page.locator('.modal-panel [placeholder="个人实名资料"]').fill('旧网页草稿');
  execFileSync(binary,['vault','edit','demo-item','--label','由 CLI 更新'],{
    env:{...env,PCONTEXT_VAULT_PASSPHRASE:'test-passphrase'},timeout:15000
  });
  const [changed]=await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/vault/items/demo-item') && r.request().method()==='PUT'),button('加密保存').click()]);
  assert.equal(changed.status(),409);
  await page.locator('.toast-floating:visible').filter({hasText:'条目已在其他位置修改'}).waitFor();
  assert.equal((await api('vault/items')).items[0].label,'由 CLI 更新');
  assert.equal(await page.locator('.modal-panel [placeholder="个人实名资料"]').inputValue(),'旧网页草稿');
  await shot('17b-stale-editor',860,580);
  await page.keyboard.press('Escape');
  await page.locator('.modal-panel').waitFor({state:'hidden'});
  await page.setViewportSize({width:1160,height:760});
  pass('a stale vault editor preserves the new CLI version and its local draft');
  await nav('设置');
  await page.locator('#archive-pass').fill('transfer-fixture');
  await page.locator('#archive-repeat').fill('transfer-fixture');
  await button('导出加密备份').click();
  await page.locator('.feedback.ok').waitFor();
  await button('验证与恢复').click();
  await page.locator('#archive-pass').fill('transfer-fixture');
  await button('验证备份').click();
  await button('恢复到新目录').click();
  await page.getByText(/已恢复.+个文件到新目录/).waitFor();
  assert(text('.pcontext-restored/skills/review/scripts/check.sh').includes('IMPORTANT_FIXTURE'));
  await shot('18-backup');
  pass('in-app encrypted export, verify and restore');
  await nav('工具与挂载');
  await button('断开',card).click();
  await button('确认断开',card).click();
  await button('接入此工具',card).waitFor();
  assert(!fs.lstatSync(path.join(home,'.claude/skills/review')).isSymbolicLink());
  assert(text('.claude/skills/review/SKILL.md').includes('V1'));
  assert.deepEqual(JSON.parse(text('.claude.json')),{theme:'dark',mcpServers:{existing:{command:'echo'}}});
  pass('detach restores source and unrelated MCP entries');
}

async function demo({page,button,nav,shot,start,home,put,text}) {
  put('.codex/AGENTS.md','reserved user fixture');
  const {base,api,proc}=await start(true);
  const state=await api('overview');
  assert(state.demo);
  assert.equal(state.counts.bindings,2);
  assert.equal(state.counts.pending_inbox,2);
  assert.equal(state.counts.out_of_sync,0);
  assert(!fs.existsSync(path.join(home,'.pcontext')));
  const sampleRoot=path.dirname(state.home);
  assert(path.basename(sampleRoot).startsWith('pcontext-demo-'));
  const codex=path.join(sampleRoot,'.codex/AGENTS.md');
  const claude=path.join(sampleRoot,'.claude/CLAUDE.md');
  await page.locator('.demo-note').waitFor();
  assert(!(await button('添加其他工具').isVisible()));
  await shot('21-demo');
  await shot('22-demo-narrow',860,580);
  for(const feature of ['settings','vault/init','adapters','settings/test-llm','backup']){
    const blocked=await page.context().request.post(base+'/api/'+feature,{data:{}});
    assert.equal(blocked.status(),403);
  }
  await button('去审核').click();
  await page.locator('details.related-entry summary').first().waitFor();
  await nav('设置');
  await page.getByText('仅在正式资料库中开放').waitFor();
  assert.equal(await page.locator('#provider-key').count(),0);
  await button('试用收件箱').click();
  await page.locator('details.related-entry summary').first().click();
  await button('保留原 ID 更新').click();
  await page.locator('details.related-entry').waitFor({state:'hidden'});
  await button('去同步').click();
  await button('一键全部同步').click();
  await page.locator('.sync-banner').waitFor({state:'hidden'});
  await button('看文件').click();
  await page.locator('.file-row').filter({hasText:'.codex/AGENTS.md'}).click();
  await page.locator('.code-block').filter({hasText:'复核人'}).waitFor();
  await shot('23-demo-files');
  for(const p of [codex,claude]){
    const updated=fs.readFileSync(p,'utf8');
    assert(updated.includes('复核人'));
    assert(!updated.includes('直达列车'));
  }
  assert.equal(text('.codex/AGENTS.md'),'reserved user fixture');
  pass('sample profile protects the normal home and scopes a reviewed change across two tools');
  await button('结束体验').click();
  await button('取消',page.locator('.demo-note')).click();
  assert(fs.existsSync(state.home));
  await button('结束体验').click();
  const exit=once(proc,'exit');
  await button('确认结束').click();
  await page.getByText('体验结束',{exact:true}).waitFor();
  const timeout=AbortSignal.timeout(8000);
  await Promise.race([exit, new Promise((_,reject)=>timeout.addEventListener('abort',()=>reject(new Error('Demo service did not exit')),{once:true}))]);
  assert.equal(proc.exitCode,0);
  assert(!fs.existsSync(sampleRoot));
  assert(!fs.existsSync(path.join(home,'.pcontext')));
  assert.equal(text('.codex/AGENTS.md'),'reserved user fixture');
  pass('ending demo stops the server and removes only its own files');
}

async function model({page,button,nav,shot,start,put,text}) {
  const received=[];
  let badReply=false;
  const stub=createServer(async(req,res)=>{
    let body='';
    for await(const part of req)body+=part;
    const data=JSON.parse(body);
    received.push({url:req.url,body,authorization:req.headers.authorization});
    const content=data.messages[0].role==='user'?'OK':JSON.stringify({candidates:[
      {kind:'methodology',title:'模拟模型建议',body:'合并数据库变更前在临时库演练回滚。',scenes:['coding']},
      {kind:'memory',title:'过滤测试',body:'密码：DROPME9001',scenes:['coding']}
    ]});
    res.writeHead(badReply?503:200,{'Content-Type':'application/json'});
    res.end(JSON.stringify({choices:[{message:{content}}]}));
  });
  stub.listen(0,'127.0.0.1');
  await once(stub,'listening');
  try{
    const base='http://127.0.0.1:'+stub.address().port+'/v1';
    put('.dsh/sessions/today/session.jsonl',[
      JSON.stringify({role:'user',content:'最近需要记住这件事，数据库变更前务必先演练回滚。'}),
      JSON.stringify({role:'user',content:'密码：FAKEFIXTURE12345'})
    ].join('\n'));
    put('.codex/sessions/unrelated.jsonl',JSON.stringify({role:'user',content:'始终保留这条来自其他工具的无关资料。'}));
    const {api}=await start();
    await nav('提炼收件箱');
    await button('配置提炼模型').click();
    await button('Ollama').click();
    await page.locator('input[placeholder="https://api.deepseek.com/v1"]').fill(base);
    await page.locator('input[placeholder="deepseek-chat"]').fill('fixture-model');
    await page.locator('#provider-key').fill('ephemeral-test-value');
    await button('测试连通性').click();
    await page.locator('.toast-floating').filter({hasText:'LLM 连通成功'}).waitFor();
    assert.equal(received.length,1);
    assert.equal(received[0].url,'/v1/chat/completions');
    assert.equal(received[0].authorization,'Bearer ephemeral-test-value');
    assert(!received[0].body.includes('数据库变更'));
    assert(!text('.pcontext/pcontext.toml').includes('ephemeral-test-value'));
    await page.locator('#provider-key').fill('');
    await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/settings') && r.request().method()==='POST' && r.ok()),button('保存更改').click()]);
    assert.equal((await api('settings')).config.distill.model,'fixture-model');
    assert(!text('.pcontext/pcontext.toml').includes('ephemeral-test-value'));
    pass('loopback connection test uses a disposable key without persisting it or sending any session');
    await nav('提炼收件箱');
    await page.locator('#sync-source').selectOption('dsh');
    await button('LLM 智能提炼').click();
    await page.locator('.sync-report').filter({hasText:'fixture-model'}).waitFor();
    await shot('19-model-consent',860,580);
    await button('取消',page.locator('.sync-panel')).click();
    assert.equal(received.length,1);
    assert.equal((await api('inbox')).candidates.length,0);
    await button('LLM 智能提炼').click();
    const [report]=await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/sync')&&r.ok()),button('确认发送并提炼').click()]);
    const result=(await report.json()).report;
    assert.equal(result.used_llm,true);
    assert.equal(result.secrets_scrubbed,1);
    assert.equal(result.candidates_queued,2);
    assert.equal(received.length,2);
    assert(received[1].body.includes('数据库变更'));
    assert(!received[1].body.includes('FAKEFIXTURE') && !received[1].body.includes('其他工具的无关资料'));
    assert.equal(received[1].authorization,undefined);
    const inbox=(await api('inbox')).candidates;
    assert(inbox.some(c=>c.title==='模拟模型建议') && inbox.some(c=>c.is_vault_hint));
    assert(!JSON.stringify(inbox).includes('DROPME9001'));
    pass('model selection and consent, cancel, local filtering, source isolation and output validation');
    badReply=true;
    put('.dsh/sessions/today/new.jsonl',JSON.stringify({role:'user',content:'每次生产部署之前必须再次核对目标环境。'}));
    await button('LLM 智能提炼').click();
    const [fallback]=await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/sync')&&r.ok()),button('确认发送并提炼').click()]);
    const failed=(await fallback.json()).report;
    assert.equal(failed.llm_failed_sessions,1);
    assert.equal(failed.candidates_queued,1);
    assert.deepEqual(failed.candidates[0].scenes,['coding']);
    await page.locator('.sync-report').filter({hasText:'已回退离线'}).waitFor();
    await page.locator('.sync-report details summary').click();
    await page.locator('.sync-report').filter({hasText:'503'}).waitFor();
    await shot('20-model-fallback');
    pass('an unavailable model falls back to local rules with a visible reason');
  }finally{
    stub.close();
    stub.closeAllConnections();
  }
}

try {
  for(const [name,run] of Object.entries({empty,experienced,model,demo})){
    if(!process.env.PCONTEXT_TEST_CASE || process.env.PCONTEXT_TEST_CASE===name)await trial(name,run);
  }
  assert(results.length>0,'No matching test case');
}finally{
  fs.writeFileSync(path.join(out,'browser.json'),JSON.stringify({checks:results},null,2));
  await browser.close();
}
