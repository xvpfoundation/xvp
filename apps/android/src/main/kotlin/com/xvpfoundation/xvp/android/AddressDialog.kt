package com.xvpfoundation.xvp.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog

/** Takes an address, and says at once what is wrong with it. */
@Composable
fun AddressDialog(onDismiss: () -> Unit, onOpen: (String) -> Unit) {
    val palette = LocalPalette.current
    val field = rememberTextFieldState()
    val address = Address.of(field.text.toString())
    val problem = (address as? Address.Invalid)?.takeIf { field.text.isNotEmpty() }?.let { stringResource(it.reason) }
    val title = stringResource(R.string.open_address)
    val focus = remember { FocusRequester() }
    fun open() {
        if (address is Address.Valid) onOpen(address.uri)
    }

    Dialog(onDismiss) {
        Column(Modifier.background(palette.canvas, Rounded).padding(24.dp), Arrangement.spacedBy(16.dp)) {
            Text(title, style = Type.Title)
            BasicTextField(
                state = field,
                modifier =
                    Modifier.fillMaxWidth()
                        .focusRequester(focus)
                        .semantics {
                            contentDescription = title
                            if (problem != null) error(problem)
                        },
                textStyle = Type.Body.copy(color = palette.body),
                keyboardOptions =
                    KeyboardOptions(
                        capitalization = KeyboardCapitalization.None,
                        autoCorrectEnabled = false,
                        keyboardType = KeyboardType.Uri,
                        imeAction = ImeAction.Go,
                    ),
                onKeyboardAction = { open() },
                lineLimits = TextFieldLineLimits.SingleLine,
                cursorBrush = SolidColor(palette.accent),
                decorator = { text ->
                    Box(Modifier.border(1.dp, palette.quiet, Rounded).padding(14.dp)) {
                        if (field.text.isEmpty()) Text(stringResource(R.string.address_hint), color = palette.quiet)
                        text()
                    }
                },
            )
            Text(problem ?: stringResource(R.string.address_about), style = Type.Small, color = palette.quiet, maxLines = 3)
            Row(Modifier.align(Alignment.End), Arrangement.spacedBy(12.dp)) {
                Button(stringResource(R.string.cancel), onDismiss)
                Button(stringResource(R.string.open), ::open, isMain = true, enabled = address is Address.Valid)
            }
        }
        LaunchedEffect(focus) { focus.requestFocus() }
    }
}
