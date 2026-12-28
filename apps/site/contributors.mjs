// Who has a commit on main, asked from GitHub. The build puts the list on the Foundation page. The
// Worker keeps it up to date, so that a merge needs no deploy.
const address = 'https://api.github.com/repos/xvpfoundation/xvp/contributors?per_page=100'

/** The people among the contributors, those with the most commits first. */
export async function askGitHub(token) {
  const everybody = []
  for (let page = address; page;) {
    const response = await fetch(page, {
      headers: { 'User-Agent': 'xvp-site', ...(token && { Authorization: `Bearer ${token}` }) },
      signal: AbortSignal.timeout(5000),
    })
    if (!response.ok) throw new Error('GitHub returned ' + response.status)
    everybody.push(...(await response.json()))
    page = /<([^>]+)>; rel="next"/.exec(response.headers.get('Link'))?.[1]
  }
  return everybody
    .filter(({ type, login }) => type === 'User' && /^[\w-]+$/.test(login))
    .map(({ login, id }) => ({ login, id }))
}

/** One face for each. The site serves the pictures, so GitHub does not learn who visits. */
export const faces = (people) =>
  people
    .map(
      ({ login, id }) =>
        `<li><a href="https://github.com/${login}"><img src="/people/${Number(id)}" width="160" height="160" draggable="false" alt="" loading="lazy" decoding="async">${login}</a></li>`,
    )
    .join('')
