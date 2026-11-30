#!/usr/bin/env node
// Launches the native kdr binary, fetching it first if `npm install` ran with --ignore-scripts.
'use strict'
const { spawnSync } = require('child_process')
const fs = require('fs')
const { install, BIN } = require('../install.js')

function run(bin) {
  const r = spawnSync(bin, process.argv.slice(2), { stdio: 'inherit' })
  if (r.error) {
    console.error(`kdr: ${r.error.message}`)
    process.exit(1)
  }
  process.exit(r.status === null ? 1 : r.status)
}

if (fs.existsSync(BIN)) {
  run(BIN)
} else {
  install().then(run, (err) => {
    console.error(`kdr: could not download the binary: ${err.message}`)
    console.error('Other ways to install: https://github.com/BuildingTechAlternatives/kdr#install')
    process.exit(1)
  })
}
