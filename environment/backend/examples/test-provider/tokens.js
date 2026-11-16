// What the test provider's iframes share: messages to the core's page, and calls to the provider's
// own API with a token from the token handshake (see @brxsys/client), done by hand to stay one file.
;(() => {
  // The package's root, e.g. /pkg/environment-test, from the page's path.
  const base = location.pathname.replace(/\/(create|environments\/[^/]*)$/, '')

  const post = (message) => window.parent.postMessage(message, location.origin)

  const token = () =>
    new Promise((resolve, reject) => {
      const channel = new MessageChannel()
      channel.port1.onmessage = ({ data }) =>
        data.grant ? resolve(data.grant.token) : reject(new Error(data.error))
      const id = String(Math.random())
      window.parent.postMessage({ type: 'brxsys:token-request', id }, location.origin, [channel.port2])
    })

  const call = async (method, path, body) => {
    const response = await fetch(base + path, {
      method,
      headers: {
        Authorization: `Bearer ${await token()}`,
        ...(body ? { 'Content-Type': 'application/json' } : {}),
      },
      body: body ? JSON.stringify(body) : undefined,
    })
    if (!response.ok) {
      const answer = await response.json().catch(() => ({}))
      throw new Error(answer.error || `${response.status} ${response.statusText}`)
    }
  }

  window.brxsysTestProvider = { post, call }
})()
