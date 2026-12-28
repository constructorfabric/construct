import { createServer } from 'node:http'
import { execFile } from 'node:child_process'
import { clientIp, isFromGitHub, parseHookRanges, shouldDeploy, verifySignature } from './verify.mjs'
import { createSerialRunner } from './serialize.mjs'

const SECRET = process.env.DEPLOY_WEBHOOK_SECRET
if (!SECRET) throw new Error('DEPLOY_WEBHOOK_SECRET is not set')

const COMPOSE_ARGS = ['compose', '-f', '/deploy/docker-compose.yml', '--project-directory', '/deploy']

// Request body limit.
const MAX_BODY_BYTES = 1024 * 1024

const RANGES_REFRESH_MS = 60 * 60 * 1000

const META_TIMEOUT_MS = 10 * 1000

let hookRanges = null

// Keeps the last good list when a refresh fails.
async function refreshHookRanges() {
  try {
    const response = await fetch('https://api.github.com/meta', {
      headers: { 'user-agent': 'feedback-server-deploy-webhook' },
      signal: AbortSignal.timeout(META_TIMEOUT_MS),
    })
    if (!response.ok) throw new Error(`api.github.com/meta responded ${response.status}`)

    const parsed = parseHookRanges((await response.json()).hooks)
    if (!parsed) throw new Error('api.github.com/meta returned no usable hook ranges')

    hookRanges = parsed
  } catch (error) {
    console.error('could not refresh GitHub hook ranges:', error.message)
  }
}

function readBody(req, limit) {
  return new Promise((resolve, reject) => {
    const chunks = []
    let size = 0
    req.on('data', (chunk) => {
      size += chunk.length
      if (size > limit) {
        reject(new Error('body too large'))
        req.destroy()
        return
      }
      chunks.push(chunk)
    })
    req.on('end', () => resolve(Buffer.concat(chunks)))
    req.on('error', reject)
  })
}

// Every step has a time limit, so a stuck command cannot block later runs.
const PULL_TIMEOUT_MS = 10 * 60 * 1000
const UP_TIMEOUT_MS = 5 * 60 * 1000
const PRUNE_TIMEOUT_MS = 2 * 60 * 1000

function reason(error, stderr) {
  return stderr?.trim() || error.message
}

function runDeploy(done) {
  execFile('docker', [...COMPOSE_ARGS, 'pull', 'app'], { timeout: PULL_TIMEOUT_MS }, (pullError, _stdout, pullStderr) => {
    if (pullError) {
      console.error('pull failed:', reason(pullError, pullStderr))
      return done()
    }
    execFile('docker', [...COMPOSE_ARGS, 'up', '-d', 'app'], { timeout: UP_TIMEOUT_MS }, (upError, upStdout, upStderr) => {
      if (upError) {
        console.error('up failed:', reason(upError, upStderr))
        return done()
      }
      console.log('deployed:', upStdout.trim())
      execFile('docker', ['image', 'prune', '-f'], { timeout: PRUNE_TIMEOUT_MS }, (pruneError, _pruneStdout, pruneStderr) => {
        if (pruneError) console.error('prune failed:', reason(pruneError, pruneStderr))
        done()
      })
    })
  })
}

// One run at a time.
const redeploy = createSerialRunner(runDeploy, () =>
  console.log('deploy already in flight — coalescing into a single follow-up run'),
)

async function handle(req, res) {
  if (req.method !== 'POST' || req.url !== '/deploy-hook') {
    res.writeHead(404).end()
    return
  }

  const ip = clientIp(
    req.headers['cf-connecting-ip'],
    req.headers['x-forwarded-for'],
    req.socket.remoteAddress,
  )
  if (!isFromGitHub(hookRanges, ip)) {
    console.warn(`rejected ${ip}: outside GitHub's published hook ranges`)
    res.writeHead(403).end('forbidden')
    return
  }

  let raw
  try {
    raw = await readBody(req, MAX_BODY_BYTES)
  } catch {
    res.writeHead(413).end('payload too large')
    return
  }

  if (!verifySignature(SECRET, raw, req.headers['x-hub-signature-256'])) {
    console.warn(`rejected ${ip}: bad or missing X-Hub-Signature-256`)
    res.writeHead(401).end('unauthorized')
    return
  }

  const event = req.headers['x-github-event']

  if (event === 'ping') {
    res.writeHead(200).end('pong')
    return
  }

  if (event !== 'workflow_run') {
    res.writeHead(204).end()
    return
  }

  let payload
  try {
    payload = JSON.parse(raw.toString('utf8'))
  } catch {
    res.writeHead(400).end('invalid json')
    return
  }

  if (!shouldDeploy(payload)) {
    res.writeHead(204).end()
    return
  }

  res.writeHead(202).end('deploying')
  console.log(`deploying ${payload.workflow_run.head_sha} (run ${payload.workflow_run.id})`)
  redeploy()
}

const server = createServer((req, res) => {
  handle(req, res).catch((error) => {
    console.error('request failed:', error)
    if (!res.headersSent) res.writeHead(500).end('internal error')
  })
})

await refreshHookRanges()
setInterval(refreshHookRanges, RANGES_REFRESH_MS).unref()

server.listen(9000, () => console.log('deploy webhook listening on :9000'))
