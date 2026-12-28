// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { runInNewContext } from 'node:vm'
import ts from 'typescript'

const require = createRequire(import.meta.url)
const { nextTick } = require('vue')
function fixture(saved) {
  const calls = []
  let now = 10000
  const storage = new Map()
  if (saved) storage.set('rmechrevo_rules', JSON.stringify(saved))
  const mock = {
    async invoke(method, args) {
      calls.push({ method, ...args })
    }
  }
  function load(path) {
    const source = readFileSync(new URL('../src/' + path + '.ts', import.meta.url), 'utf8')
    const result = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } })
    const exports = {}
    runInNewContext(result.outputText, {
      exports, setTimeout, clearTimeout,
      Date: class extends Date { static now() { return now } },
      localStorage: { getItem: k => storage.get(k), setItem: (k, v) => storage.set(k, v) },
      require: dep => dep === '@tauri-apps/api/core' ? mock : dep === '../tuning' ? load('tuning') : dep === './constants' ? load('constants') : require(dep)
    }, {filename: path})
    return exports
  }
  return {
    calls, storage,
    connect() {
      const c = load('composables/useCommands').useCommands()
      c.online.value = c.synced.value = true
      return c
    },
    automation: () => load('composables/useAutomation').useAutomation(msg => assert.fail(msg)),
    advance: ms => { now += ms }
  }
}

test('RGB、显卡与模式广播、过期回执均不能完成当前请求', async () => {
  const f = fixture(), c = f.connect()
  for (const [action, event, payload] of [['SetRgbPower', 'RgbChanged', {enabled: true}], ['SetDgpuRuntimePower', 'GpuModeResult', {power_on: true}], ['SetMode', 'ModeChanged', {mode: 1}]]) {
    const result = c.command(action, payload)
    const id = f.calls.at(-1).requestId
    assert.ok(id)
    assert.equal(c.receipt(event, payload), false)
    assert.equal(c.receipt(event, payload, 'older'), false)
    assert.equal(c.receipt('Error', {action}, 'another-client'), false)
    assert.equal(c.pending.value, action)
    assert.equal(c.receipt(event, payload, id), true)
    assert.equal(await result, true)
    assert.equal(c.pending.value, null)
  }
})

test('强冷开关只记录匹配的 EC 回读，不弹成功提示', async () => {
  const f = fixture(), c = f.connect()
  for (const enabled of [true, false]) {
    const result = c.command('SetFanBoost', { enabled })
    const id = f.calls.at(-1).requestId
    const message = enabled ? '暴风强冷已开启（0x0751=0x40，0x0768=0x04）' : '暴风强冷已关闭（0x0751=0x00，0x0768=0x00）'
    const payload = { success: true, enabled, message }
    assert.equal(c.receipt('FanBoostChanged', payload, 'older'), false)
    assert.equal(c.receipt('FanBoostChanged', { ...payload, enabled: !enabled }, id), false)
    assert.equal(c.receipt('FanBoostChanged', payload, id), true)
    assert.equal(await result, true)
    assert.equal(c.history.value[0].message, message)
    assert.equal(c.notice.value, null)
  }
  assert.equal(c.history.value.length, 2)
})

test('断线和失败清理等待状态，旧回执不能误判重连后的同类指令', async () => {
  const f = fixture(), c = f.connect()
  const first = c.command('SetRgbBrightness', {percent: 25})
  c.disconnect()
  assert.equal(await first, false)
  c.online.value = c.synced.value = true
  const second = c.command('SetRgbBrightness', {percent: 25})
  assert.notEqual(f.calls[0].requestId, f.calls[1].requestId)
  assert.equal(c.receipt('RgbChanged', {}, f.calls[0].requestId), false)
  c.receipt('Error', {action: 'SetRgbBrightness'}, f.calls[1].requestId)
  assert.equal(await second, false)
})

test('旧规则只读取有效的电源选项，编辑后只保存两个字段，不扫描进程', async () => {
  const f = fixture({ plugged: 1, unplugged: 2, programs: [{ name: 'old', mode: 3 }] })
  const a = f.automation(), applied = []
  assert.deepEqual({ ...a.rules.value }, { plugged: 1, unplugged: 2 })
  const tick = (ac, mode) => a.evaluate(ac, mode, () => false, async target => { applied.push(target); return true })
  await tick(true, 0)
  f.advance(4000)
  await tick(true, 3) // 手动切换后，同一供电状态不抢回控制权
  await tick(false, 3)
  await tick(true, 2)
  assert.deepEqual(applied, [1, 2, 1])
  assert.deepEqual(f.calls, [])
  a.rules.value = { plugged: 3, unplugged: -1 }
  await nextTick()
  assert.deepEqual(JSON.parse(f.storage.get('rmechrevo_rules')), { plugged: 3, unplugged: -1 })
  for (const invalid of [null, '1', true, 0.5, -2, 4]) {
    const restored = fixture({ plugged: invalid, unplugged: 0 }).automation()
    assert.deepEqual({ ...restored.rules.value }, { plugged: -1, unplugged: 0 })
  }
})

test('未知供电、设备未就绪、忙碌或保持当前都不切换；取消全部规则只恢复一次', async () => {
  const f = fixture({ plugged: 1, unplugged: -1 }), a = f.automation(), applied = []
  const tick = (ac, mode, busy = false) => a.evaluate(ac, mode, () => busy, async target => { applied.push(target); return true })
  await tick(null, 0)
  await tick(true, -1)
  await tick(true, 0, true)
  await tick(false, 0)
  assert.deepEqual(applied, [])
  await tick(true, 0)
  await tick(null, 1)
  await tick(false, 1)
  assert.deepEqual(applied, [1])
  a.rules.value = { plugged: -1, unplugged: -1 }
  await nextTick()
  await tick(false, 1)
  await tick(false, 0)
  await tick(true, 0)
  assert.deepEqual(applied, [1, null])
})

test('自动切换阻止重入；失败退避；断线后重评相同规则', async () => {
  const f = fixture({ plugged: 1, unplugged: -1 }), a = f.automation()
  let finish, calls = 0
  const apply = () => { calls++; return new Promise(resolve => { finish = resolve }) }
  const tick = () => a.evaluate(true, 0, () => false, apply)
  const first = tick()
  await tick()
  assert.equal(calls, 1)
  finish(false)
  await first
  f.advance(2999)
  await tick()
  assert.equal(calls, 1)
  f.advance(1)
  const retry = tick()
  finish(true)
  await retry
  await tick()
  assert.equal(calls, 2)
  a.resetAutomation()
  const reconnect = tick()
  finish(true)
  await reconnect
  assert.equal(calls, 3)
})

test('重连后旧连接的延迟回执不影响新请求', async () => {
  const f = fixture({ plugged: 3, unplugged: 2 }), a = f.automation()
  const queue = []
  const tick = () => a.evaluate(true, 0, () => false, () => new Promise(resolve => queue.push(resolve)))
  const old = tick()
  a.resetAutomation()
  const current = tick()
  assert.equal(queue.length, 2)
  queue[0](false)
  await old
  await tick()
  assert.equal(queue.length, 2)
  queue[1](true)
  await current
  f.advance(4000)
  await tick()
  assert.equal(queue.length, 2)
})

test('规则修改与异步回执交错时按最新电源选项执行，不覆盖手动选择', async () => {
  const f = fixture({ plugged: 1, unplugged: 2 }), a = f.automation(), applied = []
  const tick = (ac, mode) => a.evaluate(ac, mode, () => false, async target => { applied.push(target); return true })
  await tick(true, 1)
  a.rules.value = { plugged: 1, unplugged: 3 }
  await nextTick()
  await tick(true, 0)
  assert.deepEqual(applied, [])
  let finish
  const pending = a.evaluate(false, 0, () => false, target => new Promise(resolve => {
    applied.push(target)
    finish = resolve
  }))
  a.rules.value = { plugged: 1, unplugged: 2 }
  await nextTick()
  finish(true)
  await pending
  await tick(true, 3)
  await tick(false, 1)
  assert.deepEqual(applied, [3, 1, 2])
})

test('自动模式只接受对应目标和请求编号；恢复时允许返回原模式', async () => {
  const f = fixture(), c = f.connect()
  const switched = c.command('SetAutomaticMode', { mode: 2 })
  const id = f.calls.at(-1).requestId
  assert.equal(c.receipt('ModeChanged', { mode: 2 }), false)
  assert.equal(c.receipt('ModeChanged', { mode: 0 }, id), false)
  assert.equal(c.receipt('ModeChanged', { mode: 2 }, id), true)
  assert.equal(await switched, true)
  const restored = c.command('SetAutomaticMode', { mode: null })
  assert.equal(c.receipt('ModeChanged', { mode: 0 }, id), false)
  assert.equal(c.receipt('ModeChanged', { mode: 0 }, f.calls.at(-1).requestId), true)
  assert.equal(await restored, true)
})
