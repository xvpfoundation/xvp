package com.xvpfoundation.xvp.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.res.stringResource
import com.xvpfoundation.xvp.XvpPlayer

@Composable
internal fun OfferButton(
    offer: Offer,
    player: XvpPlayer,
    colors: PlayerColors,
    size: ControlsSize,
    focus: PlayerFocus,
    modifier: Modifier = Modifier,
) {
    PillButton(
        text = stringResource(offer.text),
        colors = colors,
        size = size.text,
        onClick = { offer.accept(player) },
        modifier = modifier.onFocusChanged { focus.isOnOffer = it.isFocused }.focusPlace(focus.offer),
    )
}
