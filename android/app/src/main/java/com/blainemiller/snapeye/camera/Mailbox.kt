package com.blainemiller.snapeye.camera

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import com.blainemiller.snapeye.remote.PairingLink
import com.blainemiller.snapeye.remote.RemoteApi
import com.blainemiller.snapeye.remote.RemoteException

/**
 * Connecting without typing a code: the link carries the computer's address, its token and the id of
 * an offer waiting in its mailbox. Pair, fetch the offer, answer it, and post the answer back.
 */
object Mailbox {
    suspend fun connect(link: PairingLink, api: RemoteApi, answer: suspend (offerCode: String) -> String) {
        val id = link.session ?: throw RemoteException(Say.t(R.string.err_no_waiting))
        api.pair()
        val offer = api.offer(id)
        api.sendAnswer(id, answer(offer))
    }
}
