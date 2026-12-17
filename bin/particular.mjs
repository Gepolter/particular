#!/usr/bin/env node
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createConnection } from 'node:net';
import { isAbsolute, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { widget, doctor, serviceUnit } from './desktop.mjs';

const help = `Particular — particle-life wallpaper for Wayland
  particular start                     Run the wallpaper in the foreground
  particular stop                      Stop this user's wallpaper
  particular status --json             Query the renderer (also works when stopped)
  particular widget toggle             Open/close the Eww panel [--monitor NAME] [--anchor 'top left']
  particular doctor                    Check desktop prerequisites
  particular service unit              Print an optional systemd user unit for this installation
  particular control --get-state       Print the renderer's current settings as JSON
  particular control --speed N         Set speed (0 to 2)
  particular control --softness N      Feather particle edges (0 to 1)
  particular control --family NAME --color '#RRGGBB' --size N --opacity N
                                       Set any subset: size 0.25–4, opacity 0–1
  particular control --matrix A B N    Set attraction from A to B (-1 to 1)
  particular control --randomize       Randomize all family attractions
  particular control --undo            Undo the last settings change in this session
  particular scene list                List built-in and saved scenes as JSON
  particular scene save NAME           Save all settings as a new named scene
  particular scene load NAME           Apply a scene to the running wallpaper
  particular control --save-default    Save current settings as a preset
  particular control --reset-default   Apply preset (factory settings if none)
Families: red, orange, yellow, green, blue, purple.`;
const families = ['red', 'orange', 'yellow', 'green', 'blue', 'purple'];

function value(text, min, max) {
  const n = Number(text);
  if (!text?.trim() || !Number.isFinite(n) || n < min || n > max) throw Error(`Expected a number from ${min} to ${max}.`);
  return n;
}

function control(args) {
  const simple = new Map([['--get-state', 'get_state'], ['--save-default', 'save_default'], ['--reset-default', 'reset_default'], ['--undo', 'undo']]);
  if (args.length === 1 && simple.has(args[0])) return { command: simple.get(args[0]) };
  if (!args.length) throw Error('Choose a control option. See particular --help.');
  const request = { command: 'update', matrix: {} };
  let family;
  while (args.length) {
    const option = args.shift();
    switch (option) {
      case '--speed': request.speed = value(args.shift(), 0, 2); break;
      case '--softness': request.softness = value(args.shift(), 0, 1); break;
      case '--family': {
        const name = args.shift();
        if (!families.includes(name)) throw Error(`Choose families from: ${families.join(', ')}.`);
        request.families ??= {}; family = (request.families[name] ??= {});
        break;
      }
      case '--size': case '--opacity': case '--red': case '--green': case '--blue': case '--color': {
        if (!family) throw Error(`Use --family NAME before ${option}.`);
        const raw = args.shift();
        if (option === '--color') {
          if (!/^#[a-f0-9]{6}$/i.test(raw)) throw Error('Expected a hex color such as #77bbff.');
          ['red', 'green', 'blue'].forEach((key, i) => { family[key] = parseInt(raw.slice(1+i*2, 3+i*2), 16)/255; });
        } else family[option.slice(2)] = option === '--size' ? value(raw, 0.25, 4) : value(raw, 0, 1);
        break;
      }
      case '--matrix': {
        const [from, to] = args.splice(0, 2);
        if (![from, to].every(f => families.includes(f))) throw Error(`Choose families from: ${families.join(', ')}.`);
        request.matrix[`${from}_to_${to}`] = value(args.shift(), -1, 1);
        break;
      }
      case '--randomize':
        for (const a of families) for (const b of families) request.matrix[`${a}_to_${b}`] = Math.random() * 2 - 1;
        break;
      default: throw Error(`Unexpected option: ${option}. See particular --help.`);
    }
  }
  return request;
}

function scene(args) {
  if (args.length === 1 && args[0] === 'list') return {command:'list_scenes'};
  if (args.length !== 2 || !['save','load'].includes(args[0])) throw Error('Usage: particular scene list | save NAME | load NAME');
  if (!/^[a-z0-9][a-z0-9-]{0,47}$/.test(args[1])) throw Error('Use 1–48 lowercase letters, digits or hyphens; start with a letter or digit.');
  return {command:`${args[0]}_scene`, name:args[1]};
}

async function exchange(request) {
  const dir = process.env.XDG_RUNTIME_DIR;
  if (!dir || !isAbsolute(dir)) throw Error('Run inside your Wayland session with XDG_RUNTIME_DIR set.');
  const socket = createConnection(join(dir, 'particular.sock'));
  socket.setTimeout(5000, () => socket.destroy(Error('Renderer did not reply in time.')));
  try {
    socket.end(JSON.stringify(request));
    let response = '';
    for await (const chunk of socket) response += chunk;
    if (!response) throw Error('Renderer closed the connection without confirming the command.');
    const result = JSON.parse(response);
    if (!result.ok) throw Error(result.error);
    return result;
  } catch (e) {
    if (['ENOENT', 'ECONNREFUSED'].includes(e.code)) throw Object.assign(Error('No running wallpaper. Run particular start first.'), {code: 'STOPPED'});
    throw e;
  } finally { socket.destroy(); }
}

async function send(request) {
  const result = await exchange(request);
  return request.command === 'list_scenes' ? result.scenes : result.state;
}

async function status() {
  try {
    const {state, can_undo} = await exchange({command:'get_state'});
    return {running:true, state, can_undo};
  }
  catch (e) { if (e.code === 'STOPPED') return {running:false, state:null}; throw e; }
}

async function start() {
  if (!process.env.WAYLAND_DISPLAY && !process.env.WAYLAND_SOCKET) throw Error('No Wayland display. Run particular start inside Hyprland or another layer-shell session.');
  const child = spawn(fileURLToPath(new URL('../native/particle-paper', import.meta.url)), [], { stdio: 'inherit' });
  const interrupt = () => child.kill('SIGINT');
  const terminate = () => child.kill('SIGTERM');
  process.on('SIGINT', interrupt).on('SIGTERM', terminate);
  try {
    const [code, signal] = await once(child, 'exit');
    if (signal && !['SIGINT', 'SIGTERM'].includes(signal)) throw Error(`renderer terminated by ${signal}`);
    process.exitCode = code ?? (signal === 'SIGINT' ? 130 : 143);
  } catch (e) {
    throw Error(`Cannot launch the bundled Linux x64 renderer: ${e.message}. Reinstall the release or run pnpm build in the source checkout.`);
  } finally { process.off('SIGINT', interrupt).off('SIGTERM', terminate); }
}

try {
  const [cmd, ...args] = process.argv.slice(2);
  if (!cmd || cmd === '--help' || cmd === '-h') console.log(help);
  else if (cmd === 'start' && !args.length) await start();
  else if (cmd === 'stop' && !args.length) await send({ command: 'stop' });
  else if (cmd === 'control') console.log(JSON.stringify(await send(control(args))));
  else if (cmd === 'scene') console.log(JSON.stringify(await send(scene(args))));
  else if (cmd === 'status' && (!args.length || args.join(' ') === '--json')) {
    const result = await status(); console.log(args.length ? JSON.stringify(result) : result.running ? 'running' : 'stopped');
  } else if (cmd === 'widget') await widget(args, {control, scene, send, exchange, status});
  else if (cmd === 'service' && args.join(' ') === 'unit') process.stdout.write(serviceUnit());
  else if (cmd === 'doctor' && !args.length) await doctor(status);
  else throw Error('Unknown command or arguments. See particular --help.');
} catch (e) {
  console.error(`particular: ${e.message}`);
  process.exitCode = 1;
}
