// Who has a commit on main. The build asks GitHub and puts the list on the Foundation page.
const repository = 'https://api.github.com/repos/xvpfoundation/xvp'

/** The people among the contributors, those with the most commits first. */
export async function askGitHub(token) {
  const ask = async (address) => {
    const response = await fetch(address, {
      headers: { 'User-Agent': 'xvp-site', ...(token && { Authorization: `Bearer ${token}` }) },
      signal: AbortSignal.timeout(5000),
    })
    if (!response.ok) throw new Error('GitHub returned ' + response.status)
    return response
  }
  const everybody = []
  for (let page = repository + '/contributors?per_page=100'; page;) {
    const response = await ask(page)
    everybody.push(...(await response.json()))
    page = /<([^>]+)>; rel="next"/.exec(response.headers.get('Link'))?.[1]
  }
  // GitHub counts late, so somebody new can be missing after a merge. The commits have them.
  const commits = await (await ask(repository + '/commits?per_page=100')).json()
  everybody.push(...commits.map(({ author }) => author))
  const people = new Map()
  for (const person of everybody)
    if (person?.type === 'User' && /^[\w-]+$/.test(person.login) && !people.has(person.id))
      people.set(person.id, { login: person.login, id: person.id })
  return [...people.values()]
}

/** The people that the live site shows now. */
async function askLiveSite() {
  const response = await fetch('https://xvpfoundation.com/about/', {
    signal: AbortSignal.timeout(5000),
  })
  if (!response.ok) throw new Error('The live site returned ' + response.status)
  const found = (await response.text()).matchAll(
    /href="https:\/\/github\.com\/([\w-]+)"><img src="\/people\/(\d+)"/g,
  )
  return Array.from(found, ([, login, id]) => ({ login, id: Number(id) }))
}

/** The list for a build. A build without one stops, so the site never loses its contributors. */
export async function readContributors(token) {
  const people = await askGitHub(token).catch((error) => {
    console.warn(`Contributors from the live site: ${error.message}.`)
    return askLiveSite()
  })
  if (!people.length) throw new Error('No contributors')
  return people
}

/** One face for each. The site serves the pictures, so GitHub does not learn who visits. */
export const faces = (people) =>
  people
    .map(
      ({ login, id }) =>
        `<li><a href="https://github.com/${login}"><img src="/people/${Number(id)}" width="160" height="160" draggable="false" alt="" loading="lazy" decoding="async">${login}</a></li>`,
    )
    .join('')
