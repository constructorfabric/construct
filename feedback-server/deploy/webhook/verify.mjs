import { createHmac, timingSafeEqual } from 'node:crypto'
import { BlockList, isIPv4, isIPv6 } from 'node:net'

export const DEPLOY_WORKFLOW = 'feedback-server image'
export const DEPLOY_BRANCH = 'main'

// Checks the X-Hub-Signature-256 header against the raw request body.
export function verifySignature(secret, rawBody, header) {
  if (typeof header !== 'string' || header === '') return false

  const expected = `sha256=${createHmac('sha256', secret).update(rawBody).digest('hex')}`
  const expectedBuf = Buffer.from(expected)
  const providedBuf = Buffer.from(header)

  return expectedBuf.length === providedBuf.length && timingSafeEqual(expectedBuf, providedBuf)
}

// Turns a list of CIDR ranges into a block list; null when nothing in it is usable.
export function parseHookRanges(hooks) {
  if (!Array.isArray(hooks) || hooks.length === 0) return null

  const ranges = new BlockList()
  let added = 0
  for (const entry of hooks) {
    if (typeof entry !== 'string') continue
    const [address, prefix] = entry.split('/')
    const bits = Number(prefix)
    if (!Number.isInteger(bits)) continue

    if (isIPv4(address)) {
      ranges.addSubnet(address, bits, 'ipv4')
      added += 1
    } else if (isIPv6(address)) {
      ranges.addSubnet(address, bits, 'ipv6')
      added += 1
    }
  }

  return added > 0 ? ranges : null
}

// ::ffff:1.2.3.4 -> 1.2.3.4
function normalizeIp(ip) {
  if (ip.startsWith('::ffff:')) {
    const mapped = ip.slice('::ffff:'.length)
    if (isIPv4(mapped)) return mapped
  }
  return ip
}

export function clientIp(cfConnectingIp, forwardedFor, remoteAddress) {
  if (typeof cfConnectingIp === 'string' && cfConnectingIp.trim() !== '') {
    return normalizeIp(cfConnectingIp.trim())
  }
  if (typeof forwardedFor === 'string' && forwardedFor.trim() !== '') {
    const hops = forwardedFor.split(',')
    return normalizeIp(hops[hops.length - 1].trim())
  }
  return normalizeIp(remoteAddress ?? '')
}

export function isFromGitHub(ranges, ip) {
  if (ranges === null) return true
  if (isIPv4(ip)) return ranges.check(ip, 'ipv4')
  if (isIPv6(ip)) return ranges.check(ip, 'ipv6')
  return false
}

export function shouldDeploy(payload) {
  const run = payload?.workflow_run
  return (
    payload?.action === 'completed' &&
    run?.event === 'push' &&
    run?.name === DEPLOY_WORKFLOW &&
    run?.head_branch === DEPLOY_BRANCH &&
    run?.conclusion === 'success'
  )
}
