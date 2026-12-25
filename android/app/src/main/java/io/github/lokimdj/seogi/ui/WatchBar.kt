package io.github.lokimdj.seogi.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lokimdj.seogi.R

/** Where the offer of Seogi for the watch is. */
enum class WatchOffer { ASK, OPENING, OPENED, FAILED }

/**
 * A small card that comes down from the top (#278): offers Seogi for a connected
 * watch without it, then says to press install on the watch. The screen under
 * it stays usable. Null takes it back up.
 */
@Composable
fun WatchBar(offer: WatchOffer?, onInstall: () -> Unit, onDismiss: () -> Unit, modifier: Modifier = Modifier) {
    // What it said last, while it goes back up.
    var last by remember { mutableStateOf(WatchOffer.ASK) }
    if (offer != null) last = offer
    val still = LocalReduceMotion.current
    AnimatedVisibility(
        visible = offer != null,
        modifier = modifier,
        enter = if (still) EnterTransition.None else slideInVertically { -it } + fadeIn(),
        exit = if (still) ExitTransition.None else slideOutVertically { -it } + fadeOut(),
    ) { WatchCard(last, onInstall, onDismiss) }
}

@Composable
private fun WatchCard(offer: WatchOffer, onInstall: () -> Unit, onDismiss: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp)
            .clip(RoundedCornerShape(18.dp)).background(pal.s2)
            // Touches on the card stay on it, not on what lies under.
            .pointerInput(Unit) {}.padding(start = 20.dp, end = 8.dp, top = 16.dp, bottom = 6.dp),
    ) {
        WatchPicture(Modifier.padding(bottom = 10.dp))
        Column(Modifier.weight(1f).padding(start = 18.dp)) {
            Column(Modifier.padding(top = 4.dp, end = 12.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }) {
                T(
                    stringResource(
                        when (offer) {
                            WatchOffer.ASK -> R.string.watch_ask
                            WatchOffer.OPENING -> R.string.watch_opening
                            WatchOffer.OPENED -> R.string.watch_opened
                            WatchOffer.FAILED -> R.string.watch_failed
                        },
                    ),
                    size = 16.sp,
                )
                T(
                    stringResource(
                        when (offer) {
                            WatchOffer.ASK, WatchOffer.OPENING -> R.string.watch_ask_why
                            WatchOffer.OPENED -> R.string.watch_opened_why
                            WatchOffer.FAILED -> R.string.watch_failed_why
                        },
                    ),
                    size = 13.sp, color = pal.t2, quiet = true, modifier = Modifier.padding(top = 3.dp),
                )
            }
            // Its height stays while it opens, so nothing jumps.
            Row(Modifier.fillMaxWidth().padding(top = 12.dp).heightIn(min = 42.dp), horizontalArrangement = Arrangement.End) {
                when (offer) {
                    WatchOffer.ASK, WatchOffer.FAILED -> {
                        Key(R.string.watch_later, quiet = true, onDismiss)
                        Key(if (offer == WatchOffer.ASK) R.string.watch_go else R.string.watch_again, quiet = false, onInstall)
                    }
                    WatchOffer.OPENED -> Key(R.string.ok, quiet = false, onDismiss)
                    WatchOffer.OPENING -> Unit
                }
            }
        }
    }
}

/** A round watch with Seogi's record key on it, as the watch app looks. */
@Composable
private fun WatchPicture(modifier: Modifier = Modifier) {
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(34.dp, 13.dp).clip(RoundedCornerShape(topStart = 6.dp, topEnd = 6.dp)).background(pal.t3.copy(alpha = 0.55f)))
        Box(
            Modifier.size(72.dp).clip(CircleShape).background(WatchInk).border(2.dp, pal.t3, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Image(
                painterResource(R.drawable.ic_mark), contentDescription = null,
                colorFilter = ColorFilter.tint(WatchPaper), modifier = Modifier.size(56.dp),
            )
        }
        Box(Modifier.size(34.dp, 13.dp).clip(RoundedCornerShape(bottomStart = 6.dp, bottomEnd = 6.dp)).background(pal.t3.copy(alpha = 0.55f)))
    }
}

// The watch app's own colours: it is dark whatever the phone's theme is.
private val WatchInk = Color(0xFF191512)
private val WatchPaper = Color(0xFFEDE8DF)

@Composable
private fun Key(text: Int, quiet: Boolean, onClick: () -> Unit) {
    T(
        stringResource(text), size = 15.sp, color = if (quiet) pal.t3 else pal.t1, quiet = quiet, maxLines = 1,
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick).padding(horizontal = 12.dp, vertical = 10.dp),
    )
}
