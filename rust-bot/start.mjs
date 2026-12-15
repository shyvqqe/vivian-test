import { spawn } from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'

const nodelinkPort = Number(process.env.NODELINK_PORT || '2333')
const nodelinkPassword =
  process.env.NODELINK_PASSWORD ||
  process.env.LAVALINK_PASSWORD ||
  'vivian-nodelink-local'

function buildStreamSettings(q, server) {
  const network = q.get('type') || 'tcp'
  const security = q.get('security') || 'none'
  const sni = q.get('sni') || server
  const insecure =
    q.get('allowInsecure') === '1' || q.get('insecure') === '1'
  const fp = q.get('fp') || undefined
  const host = q.get('host') || undefined
  const path = q.get('path') || '/'
  const serviceName = q.get('serviceName') || ''

  const streamSettings = {
    network,
    security
  }

  if (security === 'tls') {
    streamSettings.tlsSettings = {
      serverName: sni,
      allowInsecure: insecure,
      fingerprint: fp
    }
  } else if (security === 'reality') {
    streamSettings.realitySettings = {
      show: false,
      fingerprint: fp || 'chrome',
      serverName: sni,
      publicKey: q.get('pbk') || '',
      shortId: q.get('sid') || '',
      spiderX: q.get('spx') || ''
    }
  }

  if (network === 'ws') {
    streamSettings.wsSettings = {
      path,
      headers: host ? { Host: host } : undefined
    }
  } else if (network === 'grpc') {
    streamSettings.grpcSettings = {
      serviceName
    }
  }

  return streamSettings
}

function wrapXrayOutbounds(outbounds) {
  return {
    log: { loglevel: 'warning' },
    inbounds: [
      { listen: '127.0.0.1', port: 10808, protocol: 'http' },
      {
        listen: '127.0.0.1',
        port: 10809,
        protocol: 'socks',
        settings: { udp: false }
      }
    ],
    outbounds
  }
}

function buildXrayConfig(rawInput) {
  let proxyUri = rawInput.trim()
  if (!proxyUri.startsWith('{') && !proxyUri.includes('://')) {
    try {
      const decoded = Buffer.from(proxyUri, 'base64').toString('utf8').trim()
      if (decoded.startsWith('{')) {
        proxyUri = decoded
      } else {
        const line = decoded
          .split(/\r?\n/)
          .map((s) => s.trim())
          .find((s) => s.includes('://') || s.startsWith('{'))
        if (line) {
          proxyUri = line
        }
      }
    } catch {}
  }

  if (proxyUri.startsWith('{')) {
    const parsedJson = JSON.parse(proxyUri)
    if (Array.isArray(parsedJson.outbounds) && parsedJson.outbounds.length > 0) {
      return wrapXrayOutbounds(parsedJson.outbounds)
    }
    if (parsedJson.protocol && parsedJson.settings) {
      return wrapXrayOutbounds([parsedJson])
    }
    return null
  }

  const parsed = new URL(proxyUri)
  const proto = parsed.protocol.replace(':', '').toLowerCase()
  const server = parsed.hostname
  const port = Number(parsed.port || '443')
  const q = parsed.searchParams

  let outbound
  if (proto === 'trojan') {
    if (!q.has('security')) {
      q.set('security', 'tls')
    }
    outbound = {
      protocol: 'trojan',
      settings: {
        servers: [
          {
            address: server,
            port,
            password: decodeURIComponent(parsed.username)
          }
        ]
      },
      streamSettings: buildStreamSettings(q, server)
    }
  } else if (proto === 'vless') {
    outbound = {
      protocol: 'vless',
      settings: {
        vnext: [
          {
            address: server,
            port,
            users: [
              {
                id: decodeURIComponent(parsed.username),
                encryption: q.get('encryption') || 'none',
                flow: q.get('flow') || undefined
              }
            ]
          }
        ]
      },
      streamSettings: buildStreamSettings(q, server)
    }
  } else {
    return null
  }

  return wrapXrayOutbounds([outbound])
}

function waitForPort(port, host, timeoutMs) {
  const deadline = Date.now() + timeoutMs
  return new Promise((resolve, reject) => {
    const attempt = () => {
      const socket = net.createConnection({ port, host })
      socket.once('connect', () => {
        socket.destroy()
        resolve()
      })
      socket.once('error', () => {
        socket.destroy()
        if (Date.now() >= deadline) {
          reject(new Error(`Timed out waiting for ${host}:${port}`))
          return
        }
        setTimeout(attempt, 150)
      })
    }
    attempt()
  })
}

const children = new Set()
let shuttingDown = false

function shutdown(code) {
  if (shuttingDown) return
  shuttingDown = true
  for (const child of children) {
    if (!child.killed) {
      child.kill('SIGTERM')
    }
  }
  setTimeout(() => process.exit(code), 300)
}

process.on('SIGTERM', () => shutdown(0))
process.on('SIGINT', () => shutdown(0))

fs.mkdirSync('/tmp/vivian_tts', { recursive: true })

if (
  !fs.existsSync('/opt/nodelink/config.ts') &&
  fs.existsSync('/opt/nodelink/config.default.ts')
) {
  fs.copyFileSync('/opt/nodelink/config.default.ts', '/opt/nodelink/config.ts')
}
if (
  !fs.existsSync('/opt/nodelink/config.js') &&
  fs.existsSync('/opt/nodelink/config.default.js')
) {
  fs.copyFileSync('/opt/nodelink/config.default.js', '/opt/nodelink/config.js')
}

const botProc = spawn('/usr/local/bin/vivian-bot', [], {
  env: {
    ...process.env,
    NODELINK_URL: process.env.NODELINK_URL || `http://127.0.0.1:${nodelinkPort}`,
    NODELINK_PASSWORD: nodelinkPassword
  },
  stdio: 'inherit'
})
children.add(botProc)

botProc.on('error', (err) => {
  console.error('[vivian-launcher] Failed to start vivian-bot:', err)
  shutdown(1)
})

botProc.on('exit', (code) => {
  if (!shuttingDown) {
    console.error(`[vivian-launcher] vivian-bot exited with code ${code}`)
    shutdown(code ?? 1)
  }
})

const nodelinkEnv = {
  ...process.env,
  NODELINK_SERVER_HOST: '127.0.0.1',
  NODELINK_SERVER_PORT: String(nodelinkPort),
  NODELINK_SERVER_PASSWORD: nodelinkPassword,
  NODELINK_SERVER_USEBUNSERVER: 'false',
  NODELINK_CLUSTER_ENABLED: 'false',
  NODELINK_CLUSTER_SPECIALIZEDSOURCEWORKER_ENABLED: 'false',
  NODELINK_LOGGING_LEVEL: process.env.NODELINK_LOGGING_LEVEL || 'info',
  NODELINK_SOURCES_YOUTUBE_ENABLED: 'true',
  NODELINK_SOURCES_SOUNDCLOUD_ENABLED: 'true',
  NODELINK_SOURCES_SPOTIFY_ENABLED: 'true',
  NODELINK_SOURCES_YANDEXMUSIC_ENABLED: 'true',
  NODELINK_SOURCES_VKMUSIC_ENABLED: 'true',
  NODELINK_SOURCES_HTTP_ENABLED: 'true',
  NODELINK_SOURCES_LOCAL_ENABLED: 'true',
  NODELINK_SOURCES_LOCAL_BASEPATH: '/tmp/vivian_tts'
}

if (process.env.VK_MUSIC_TOKEN && process.env.VK_MUSIC_TOKEN.trim()) {
  nodelinkEnv.NODELINK_SOURCES_VKMUSIC_USERTOKEN = process.env.VK_MUSIC_TOKEN.trim()
}
if (process.env.VK_MUSIC_COOKIE && process.env.VK_MUSIC_COOKIE.trim()) {
  nodelinkEnv.NODELINK_SOURCES_VKMUSIC_USERCOOKIE = process.env.VK_MUSIC_COOKIE.trim()
}

const vpnProxyUri = (process.env.VPN_PROXY_URI || '').trim()
if (vpnProxyUri) {
  if (
    vpnProxyUri.startsWith('http://') ||
    vpnProxyUri.startsWith('https://') ||
    vpnProxyUri.startsWith('socks5://') ||
    vpnProxyUri.startsWith('socks5h://')
  ) {
    if (!nodelinkEnv.NODELINK_SOURCES_YOUTUBE_PROXIES) {
      nodelinkEnv.NODELINK_SOURCES_YOUTUBE_PROXIES = JSON.stringify([
        { url: vpnProxyUri }
      ])
    }
    console.log('[vivian-launcher] Configured direct YouTube proxy URL')
  } else {
    try {
      const xrayCfg = buildXrayConfig(vpnProxyUri)
      if (xrayCfg) {
        fs.writeFileSync('/tmp/xray.json', JSON.stringify(xrayCfg, null, 2))
        const xrayProc = spawn('/usr/local/bin/xray', ['run', '-c', '/tmp/xray.json'], {
          stdio: 'inherit'
        })
        children.add(xrayProc)
        xrayProc.on('error', (err) => {
          console.error('[vivian-launcher] Xray error:', err)
        })
        xrayProc.on('exit', (code) => {
          children.delete(xrayProc)
          if (!shuttingDown) {
            console.error(`[vivian-launcher] Xray exited with code ${code}`)
          }
        })
        try {
          await waitForPort(10808, '127.0.0.1', 3500)
          if (!nodelinkEnv.NODELINK_SOURCES_YOUTUBE_PROXIES) {
            nodelinkEnv.NODELINK_SOURCES_YOUTUBE_PROXIES = JSON.stringify([
              { url: 'http://127.0.0.1:10808' }
            ])
          }
          console.log('[vivian-launcher] Xray YouTube proxy bridge ready on 127.0.0.1:10808')
        } catch (err) {
          console.error('[vivian-launcher] Xray proxy wait timed out:', err.message)
        }
      }
    } catch (err) {
      console.error('[vivian-launcher] Failed to parse/start Xray proxy:', err)
    }
  }
}

const nodelinkEntry = fs.existsSync('/opt/nodelink/src/index.ts')
  ? 'src/index.ts'
  : 'src/index.js'

let nodelinkRestarts = 0
function startNodeLink() {
  if (shuttingDown) return
  const proc = spawn(
    '/usr/local/bin/node',
    ['--dns-result-order=ipv4first', '--experimental-strip-types', nodelinkEntry],
    {
      cwd: '/opt/nodelink',
      env: nodelinkEnv,
      stdio: 'inherit'
    }
  )
  children.add(proc)

  proc.on('error', (err) => {
    console.error('[vivian-launcher] Failed to spawn NodeLink:', err)
  })

  proc.on('exit', (code) => {
    children.delete(proc)
    if (shuttingDown) return
    nodelinkRestarts += 1
    console.error(`[vivian-launcher] NodeLink exited with code ${code} (attempt ${nodelinkRestarts})`)
    if (nodelinkRestarts <= 5) {
      setTimeout(startNodeLink, 3000)
    }
  })

  waitForPort(nodelinkPort, '127.0.0.1', 25000)
    .then(() => {
      console.log(`[vivian-launcher] NodeLink listening on 127.0.0.1:${nodelinkPort}`)
    })
    .catch((err) => {
      console.error('[vivian-launcher] NodeLink readiness check:', err.message)
    })
}

startNodeLink()
