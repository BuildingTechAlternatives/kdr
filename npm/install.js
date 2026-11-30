#!/usr/bin/env node
// Fetches the native kdr binary for this machine from the GitHub release that matches this
// package's version, checks it against the release's SHA256SUMS and keeps it in ./vendor.
'use strict'
const crypto = require('crypto')
const fs = require('fs')
const https = require('https')
const path = require('path')

const { version } = require('./package.json')
const REPO = 'BuildingTechAlternatives/kdr'
const OS = { linux: 'linux', darwin: 'darwin', win32: 'windows' }[process.platform]
const ARCH = { x64: 'x86_64', arm64: process.platform === 'darwin' ? 'arm64' : 'aarch64' }[process.arch]
const EXE = process.platform === 'win32' ? '.exe' : ''
const ASSET = `kdr-${OS}-${ARCH}${EXE}`
const VENDOR = path.join(__dirname, 'vendor')
const BIN = path.join(VENDOR, `kdr${EXE}`)

function get(url, redirects = 5) {
  return new Promise((resolve, reject) => {
    https.get(url, { headers: { 'user-agent': 'kdr-npm-installer' } }, (res) => {
      if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location && redirects > 0) {
        res.resume()
        return resolve(get(new URL(res.headers.location, url).toString(), redirects - 1))
      }
      if (res.statusCode !== 200) {
        res.resume()
        return reject(new Error(`GET ${url} → HTTP ${res.statusCode}`))
      }
      const chunks = []
      res.on('data', (c) => chunks.push(c))
      res.on('end', () => resolve(Buffer.concat(chunks)))
      res.on('error', reject)
    }).on('error', reject)
  })
}

async function install() {
  if (!OS || !ARCH) throw new Error(`no kdr build for ${process.platform}/${process.arch}`)
  if (fs.existsSync(BIN)) return BIN
  const base = `https://github.com/${REPO}/releases/download/v${version}`
  const [bin, sums] = await Promise.all([get(`${base}/${ASSET}`), get(`${base}/SHA256SUMS`)])
  const line = sums.toString('utf8').split('\n').find((l) => l.trim().endsWith(` ${ASSET}`))
  const want = line && line.split(/\s+/)[0]
  const got = crypto.createHash('sha256').update(bin).digest('hex')
  if (!want || want !== got) throw new Error(`checksum mismatch for ${ASSET}`)
  fs.mkdirSync(VENDOR, { recursive: true })
  const tmp = `${BIN}.${process.pid}.tmp`
  fs.writeFileSync(tmp, bin, { mode: 0o755 })
  fs.renameSync(tmp, BIN)
  return BIN
}

module.exports = { install, BIN }

if (require.main === module) {
  install().catch((err) => {
    // never fail `npm install`; the launcher retries on first run
    console.warn(`kdr: could not fetch the binary yet (${err.message}); it will retry on first run.`)
  })
}
