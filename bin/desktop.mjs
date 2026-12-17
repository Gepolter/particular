import { execFile, execFileSync, spawn, spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { promisify } from 'node:util';
import { accessSync, closeSync, constants, existsSync, lstatSync, openSync, readFileSync } from 'node:fs';
import { dirname, isAbsolute, join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const local = p => fileURLToPath(new URL(p, import.meta.url));
const renderer = local('../native/particle-paper');
const config = local('../desktop/eww');
const cli = local('./particular.mjs');
export function serviceUnit() {
  const quoted = renderer.replace(/[\\"]/g, '\\$&').replaceAll('%', '%%').replaceAll('$', '$$$$');
  return readFileSync(local('../desktop/particular.service'), 'utf8').replace('/usr/lib/particular/native/particle-paper', () => `"${quoted}"`);
}
function runtime() {
  const dir = process.env.XDG_RUNTIME_DIR;
  if (!dir || !isAbsolute(dir)) throw Error('Set XDG_RUNTIME_DIR in your Wayland session.');
  return dir;
}

export async function doctor(status) {
  const check = (label, ok, hint) => console.log(`${ok ? 'OK' : 'CHECK'}  ${label}${ok ? '' : ': '+hint}`);
  let executable = true;
  try { accessSync(renderer, constants.X_OK); } catch { executable = false; }
  check('Bundled renderer', executable, renderer);
  const dir = process.env.XDG_RUNTIME_DIR || '';
  const display = process.env.WAYLAND_DISPLAY || '';
  check('Wayland display', !!display && existsSync(isAbsolute(display) ? display : join(dir,display)), 'run from a layer-shell compositor session');
  check('Runtime directory', isAbsolute(dir) && existsSync(dir), 'check XDG_RUNTIME_DIR');
  check('Eww (optional)', spawnSync('eww',['--version']).status === 0, 'install a Wayland build of eww to use the panel');
  try { console.log(`Renderer socket: ${(await status()).running ? 'running' : 'stopped'}`); }
  catch (e) { console.log(`Renderer socket: ${e.message}`); }
}

async function launch(status) {
  if (process.env.PARTICULAR_USE_SYSTEMD === '1') {
    execFileSync('systemctl', ['--user','start','particular.service']);
  } else {
    const log = join(runtime(), 'particular-renderer.log');
    const fd = openSync(log, 'w', 0o600);
    let child;
    try { child = spawn(renderer, [], {detached:true, stdio:['ignore',fd,fd]}); }
    finally { closeSync(fd); }
    await new Promise((ok,fail) => child.once('spawn',ok).once('error',fail));
    child.unref();
    for (let i=0; i<50; i++) {
      if (child.exitCode !== null || child.signalCode) throw Error(`Start failed; see ${log}`);
      if ((await status()).running) return;
      await sleep(100);
    }
    throw Error(`Renderer did not become ready; see ${log}`);
  }
}

// Eww writes short atomic lines to a private FIFO. A single listener coalesces
// slider bursts and serializes IPC, rather than launching Node for every tick.
async function promptSceneName() {
  try {
    const {stdout} = await promisify(execFile)('zenity', ['--entry', '--title=Save Particular scene', '--text=Scene name (lowercase letters, digits and hyphens):']);
    return stdout.trim();
  } catch (e) {
    if (e.code === 1) return null; // Cancel
    if (e.code === 'ENOENT') throw Error('Install zenity for Save as…, or use particular scene save NAME.');
    throw e;
  }
}

async function listen({control, scene, send, exchange, status}) {
  const input = createInterface({input:process.stdin});
  let last, error = '', queue = Promise.resolve(), timer;
  let scenes = [], gesture, editKey, lastEdit = 0;
  const edits = new Map();
  const emit = state => {
    const swatches = state.state?.colors?.map(rgba => '#'+rgba.slice(0,3).map(v => Math.round(v*255).toString(16).padStart(2,'0')).join('')) ?? [];
    const line = JSON.stringify({error, scenes, swatches, ...state});
    if (line !== last) { last = line; console.log(line); }
  };
  const refresh = async () => {
    try {
      const current = existsSync(join(runtime(),'particular.sock')) ? await status() : {running:false,state:null};
      scenes = [];
      if (current.running) {
        try { scenes = await send(scene(['list'])); }
        catch (e) { emit({...current, error:e.message}); return; }
      }
      emit(current);
    }
    catch (e) { emit({running:false,state:null,error:e.message}); }
  };
  const serial = job => { queue = queue.then(job).catch(async e => { error = e.message; await refresh(); }); };
  const flush = () => {
    clearTimeout(timer); timer = null;
    if (!edits.size) return;
    const args = [...edits.values()].flat(); edits.clear();
    const edit_group = gesture;
    serial(async () => {
      const {state, can_undo} = await exchange({...control(args), edit_group});
      error = ''; emit({running:true,state,can_undo});
    });
  };
  await refresh();
  const poll = setInterval(() => serial(refresh), 2000);
  for await (const line of input) {
    const [cmd, ...args] = line.trim().split(/\s+/);
    if (cmd === 'edit') {
      // GTK can emit value-changed while binding a refreshed state to a scale.
      const displayed = Number(args.shift());
      const max = args[0] === '--speed' ? 2 : args.includes('--size') ? 4 : 1;
      const n = Math.min(max, Number(args.at(-1))/1000);
      if (Math.abs(displayed - n) <= 0.00051) continue;
      args[args.length-1] = String(n);
      const key = args.slice(0,-1).join(' ');
      if (key !== editKey || Date.now() - lastEdit > 400) { flush(); gesture = randomUUID(); }
      editKey = key; lastEdit = Date.now();
      edits.set(key, args);
      timer ??= setTimeout(flush, 90);
    } else {
      flush(); editKey = null;
      serial(async () => {
        if (cmd === 'control') await send(control(args));
        else if (cmd === 'save-as') {
          const name = await promptSceneName();
          if (name !== null) await send(scene(['save', name]));
        } else if (cmd === 'scene') await send(scene(args));
        else throw Error('Unknown panel action');
        error = ''; await refresh();
      });
    }
  }
  clearInterval(poll); flush(); await queue;
}

export async function widget([action, ...args], api) {
  if (action === 'listen') return listen(api);
  if (action === 'start' && !args.length) return launch(api.status);
  if (action === 'stop' && !args.length) return api.send({command:'stop'});
  if (!['open','close','toggle'].includes(action)) throw Error('Usage: particular widget open|close|toggle [--monitor NAME] [--anchor "top right"]');
  const options = [];
  while (args.length) {
    const key = args.shift(), val = args.shift();
    if (!['--monitor','--anchor'].includes(key) || !val) throw Error('Expected --monitor NAME or --anchor POSITION');
    options.push(key === '--monitor' ? '--screen' : '--anchor',val);
  }
  const fifo = join(runtime(),'particular-panel.fifo');
  if (!existsSync(fifo)) {
    const mk = spawnSync('mkfifo',['-m','600',fifo]);
    if (mk.status !== 0 && !existsSync(fifo)) throw Error(`Cannot create panel FIFO: ${fifo}`);
  }
  if (!lstatSync(fifo).isFIFO()) throw Error(`Expected a FIFO at ${fifo}`);
  const result = spawnSync('eww',['--config',config,'--force-wayland',...(action === 'close' ? ['close','panel'] : ['open','panel',...(action==='toggle'?['--toggle']:[]),...options])], {
    stdio:'inherit', env:{...process.env, GDK_BACKEND:'wayland', PARTICULAR_CLI:cli, PARTICULAR_EVENTS:fifo, PARTICULAR_PANEL:config, PATH:`${dirname(process.execPath)}:${process.env.PATH}`}
  });
  if (result.error) throw Error(`Cannot run Eww: ${result.error.message}. Install a Wayland build of eww.`);
  if (result.status !== 0) throw Error(`Eww failed; inspect eww --config "${config}" logs`);
}
