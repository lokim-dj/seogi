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
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.ui.graphics.ColorFilter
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
 * One line that comes down from the top (#278): offers Seogi for a connected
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
    ) { WatchLine(last, onInstall, onDismiss) }
}

@Composable
private fun WatchLine(offer: WatchOffer, onInstall: () -> Unit, onDismiss: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp)
            .clip(RoundedCornerShape(14.dp)).background(pal.s2).padding(start = 14.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(22.dp).border(1.5.dp, pal.t2, CircleShape), contentAlignment = Alignment.Center) {
            Image(
                painterResource(R.drawable.ic_mark), contentDescription = null,
                colorFilter = ColorFilter.tint(pal.t1), modifier = Modifier.size(18.dp),
            )
        }
        T(
            stringResource(
                when (offer) {
                    WatchOffer.ASK -> R.string.watch_ask
                    WatchOffer.OPENING -> R.string.watch_opening
                    WatchOffer.OPENED -> R.string.watch_opened
                    WatchOffer.FAILED -> R.string.watch_failed
                },
            ),
            size = 14.sp,
            modifier = Modifier.weight(1f).padding(start = 10.dp, top = 13.dp, bottom = 13.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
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

@Composable
private fun Key(text: Int, quiet: Boolean, onClick: () -> Unit) {
    T(
        stringResource(text), size = 14.sp, color = if (quiet) pal.t3 else pal.t1, quiet = quiet, maxLines = 1,
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick).padding(horizontal = 10.dp, vertical = 13.dp),
    )
}
