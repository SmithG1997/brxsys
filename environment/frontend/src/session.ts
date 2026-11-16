import { createSession } from '@brxsys/client'

/** This page's session: the signed-in user's token, from the frame embedding the page. */
export const session = createSession()

/** Answers the providers' iframes' token requests, each with a token for its own package. */
export const frameHost = session.frameHost()
