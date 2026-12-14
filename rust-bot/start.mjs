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
  if (
    !proxyUri.startsWith('{') &&
    !proxyUri.includes('://')
  ) {
    try {
      const decoded = Buffer.from(proxyUri, 'base64').toString('utf8').trim()
      if (decoded.startsWith('{') || decoded.includes('://')) {
        proxyUri = decoded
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

const children = []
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
  NODELINK_SOURCES_YANDEXMUSIC_ENABLED: 'true'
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
        children.push(xrayProc)
        await waitForPort(10808, '127.0.0.1', 5000)
        if (!nodelinkEnv.NODELINK_SOURCES_YOUTUBE_PROXIES) {
          nodelinkEnv.NODELINK_SOURCES_YOUTUBE_PROXIES = JSON.stringify([
            { url: 'http://127.0.0.1:10808' }
          ])
        }
        console.log('[vivian-launcher] Xray YouTube proxy bridge ready on 127.0.0.1:10808')
      }
    } catch (err) {
      console.error('[vivian-launcher] Failed to start Xray proxy:', err)
    }
  }
}

const nodelinkProc = spawn(
  '/usr/local/bin/node',
  ['--dns-result-order=ipv4first', '--experimental-strip-types', 'src/index.ts'],
  {
    cwd: '/opt/nodelink',
    env: nodelinkEnv,
    stdio: 'inherit'
  }
)
children.push(nodelinkProc)

nodelinkProc.on('exit', (code) => {
  if (!shuttingDown) {
    console.error(`[vivian-launcher] NodeLink exited with code ${code}`)
    shutdown(code ?? 1)
  }
})

try {
  await waitForPort(nodelinkPort, '127.0.0.1', 20000)
  console.log(`[vivian-launcher] NodeLink listening on 127.0.0.1:${nodelinkPort}`)
} catch (err) {
  console.error('[vivian-launcher]', err)
  shutdown(1)
}

const botProc = spawn('/usr/local/bin/vivian-bot', [], {
  env: {
    ...process.env,
    NODELINK_URL: process.env.NODELINK_URL || `http://127.0.0.1:${nodelinkPort}`,
    NODELINK_PASSWORD: nodelinkPassword
  },
  stdio: 'inherit'
})
children.push(botProc)

botProc.on('exit', (code) => {
  if (!shuttingDown) {
    console.error(`[vivian-launcher] vivian-bot exited with code ${code}`)
    shutdown(code ?? 1)
  }
})
