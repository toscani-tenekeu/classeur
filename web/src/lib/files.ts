import type { Component } from 'solid-js';
import type { Entry } from '@/lib/types';

export const parentOf = (path: string) => (path === '/' ? '/' : path.slice(0, path.lastIndexOf('/')) || '/');
export const nameOf = (path: string) => (path === '/' ? '/' : path.slice(path.lastIndexOf('/') + 1));
export const joinPath = (dir: string, name: string) => (dir === '/' ? `/${name}` : `${dir}/${name}`);

export function extension(name: string): string {
  const lower = name.toLowerCase();
  for (const double of ['.tar.gz', '.tar.xz', '.tar.bz2', '.tar.zst']) if (lower.endsWith(double)) return double.slice(1);
  const dot = lower.lastIndexOf('.');
  return dot > 0 ? lower.slice(dot + 1) : '';
}

const IMAGE = ['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif', 'bmp', 'ico', 'svg'];
const VIDEO = ['mp4', 'webm', 'ogv', 'mov', 'mkv'];
const AUDIO = ['mp3', 'ogg', 'oga', 'wav', 'flac', 'aac', 'm4a', 'opus'];
const ARCHIVE = ['zip', 'jar', 'war', 'tar', 'gz', 'tgz', 'xz', 'txz', 'bz2', 'tbz2', 'tar.gz', 'tar.xz', 'tar.bz2', 'tar.zst', 'tzst', '7z', 'rar'];
const CODE = [
  'js', 'mjs', 'cjs', 'ts', 'tsx', 'jsx', 'vue', 'svelte', 'json', 'yaml', 'yml', 'toml', 'ini', 'conf', 'cfg', 'env', 'sh', 'bash',
  'zsh', 'py', 'rb', 'php', 'go', 'rs', 'java', 'kt', 'c', 'h', 'cpp', 'hpp', 'cs', 'sql', 'html', 'htm', 'css', 'scss', 'less',
  'xml', 'service', 'timer', 'socket', 'lua', 'pl', 'r', 'dart', 'swift', 'tf', 'hcl', 'graphql', 'proto',
];
const TEXT = ['txt', 'md', 'log', 'csv', 'tsv', 'rst', 'list', 'pem', 'crt', 'key', 'pub', 'lock'];
/** Files with these names have no extension but are text. */
const TEXT_NAMES = /^(dockerfile|makefile|caddyfile|procfile|vagrantfile|jenkinsfile|gemfile|readme|license|changelog|authors|hosts|fstab|crontab|passwd|group|shadow|sudoers|hostname|resolv\.conf|\..+rc|\..+ignore|\.env.*|\.htaccess|\.editorconfig|authorized_keys|known_hosts|config)$/i;

export type Opener = 'folder' | 'image' | 'video' | 'audio' | 'pdf' | 'archive' | 'text' | 'other';

export function openerFor(entry: Pick<Entry, 'name' | 'kind' | 'targetKind'>): Opener {
  const kind = entry.kind === 'link' ? entry.targetKind : entry.kind;
  if (kind === 'directory') return 'folder';
  if (kind !== 'file') return 'other';
  const ext = extension(entry.name);
  if (IMAGE.includes(ext)) return 'image';
  if (VIDEO.includes(ext)) return 'video';
  if (AUDIO.includes(ext)) return 'audio';
  if (ext === 'pdf') return 'pdf';
  if (ARCHIVE.includes(ext)) return 'archive';
  if (CODE.includes(ext) || TEXT.includes(ext) || TEXT_NAMES.test(entry.name) || !ext) return 'text';
  return 'other';
}

export type Icon = Component<{ class?: string; 'stroke-width'?: number }>;

/** File kinds and their icon colours, as in LitePanel's file manager. */
export const KINDS: Record<string, string> = {
  folder: '#f6b93b',
  image: '#8a3ffc',
  video: '#d02670',
  audio: '#ee5396',
  code: '#0f62fe',
  text: '#6f6f6f',
  archive: '#b28600',
  disk: '#007d79',
  pdf: '#da1e28',
  doc: '#0043ce',
  sheet: '#198038',
  slides: '#ff832b',
  font: '#4589ff',
  exe: '#393939',
  key: '#6f6f6f',
  other: '#8d8d8d',
};

const BY_EXT: Record<string, string> = {};
const add = (kind: string, exts: string) => exts.split(' ').forEach((ext) => (BY_EXT[ext] = kind));
add('image', 'png jpg jpeg gif webp svg avif bmp ico tif tiff heic');
add('video', 'mp4 webm mkv mov avi m4v ogv mpg mpeg');
add('audio', 'mp3 wav ogg oga flac m4a aac opus');
add('code', CODE.join(' '));
add('text', 'txt md markdown log csv tsv rst nfo list lock');
add('archive', ARCHIVE.join(' ') + ' zst lz');
add('disk', 'iso img dmg qcow2 vhd vhdx vmdk');
add('pdf', 'pdf');
add('doc', 'doc docx odt rtf pages');
add('sheet', 'xls xlsx ods numbers');
add('slides', 'ppt pptx odp key');
add('font', 'ttf otf woff woff2 eot');
add('exe', 'exe msi bin appimage deb rpm apk run');
add('key', 'pem crt pub');

/** The icon kind of an entry: folder, image, code, archive… */
export function kindOf(entry: Pick<Entry, 'name' | 'kind' | 'targetKind'>): string {
  const kind = entry.kind === 'link' ? entry.targetKind : entry.kind;
  if (kind === 'directory') return 'folder';
  const ext = extension(entry.name);
  if (/^(shadow|sudoers|authorized_keys)$/.test(entry.name)) return 'key';
  if (BY_EXT[ext]) return BY_EXT[ext];
  if (TEXT_NAMES.test(entry.name) || !ext) return 'text';
  return 'other';
}

export function typeLabel(entry: Pick<Entry, 'name' | 'kind' | 'targetKind'>): string {
  if (entry.kind === 'directory') return 'Folder';
  if (entry.kind === 'link') return entry.targetKind === 'directory' ? 'Link to folder' : entry.targetKind ? 'Link' : 'Broken link';
  if (entry.kind === 'other') return 'Special file';
  const ext = extension(entry.name);
  return ext ? `${ext.toUpperCase()} file` : 'File';
}

/** "0755" → "rwxr-xr-x" */
export function symbolic(mode: string): string {
  const digits = mode.slice(-3).split('').map(Number);
  return digits.map((digit) => `${digit & 4 ? 'r' : '-'}${digit & 2 ? 'w' : '-'}${digit & 1 ? 'x' : '-'}`).join('');
}

export const rawUrl = (path: string) => `/api/fs/raw?path=${encodeURIComponent(path)}`;
export const downloadUrl = (path: string) => `/api/fs/download?path=${encodeURIComponent(path)}`;
export const zipUrl = (paths: string[]) => `/api/fs/zip?${paths.map((path) => `path=${encodeURIComponent(path)}`).join('&')}`;
