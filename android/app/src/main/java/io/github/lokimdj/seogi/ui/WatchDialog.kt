package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import io.github.lokimdj.seogi.R

/** Where the offer of Seogi for the watch is. */
enum class WatchOffer { ASK, OPENING, OPENED, FAILED }

/** Offers Seogi for a connected watch without it, and says what to do on the watch once its page is open there. */
@Composable
fun WatchDialog(offer: WatchOffer, onInstall: () -> Unit, onDismiss: () -> Unit) {
    Dialog(onDismissRequest = onDismiss) { WatchOfferCard(offer, onInstall, onDismiss) }
}

@Composable
fun WatchOfferCard(offer: WatchOffer, onInstall: () -> Unit, onDismiss: () -> Unit) {
    val title = when (offer) {
        WatchOffer.ASK, WatchOffer.OPENING -> R.string.watch_title
        WatchOffer.OPENED -> R.string.watch_opened_title
        WatchOffer.FAILED -> R.string.watch_failed_title
    }
    val body = when (offer) {
        WatchOffer.ASK, WatchOffer.OPENING -> R.string.watch_body
        WatchOffer.OPENED -> R.string.watch_opened_body
        WatchOffer.FAILED -> R.string.watch_failed_body
    }
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(pal.s1)
            .padding(start = 22.dp, end = 22.dp, top = 24.dp, bottom = 8.dp),
    ) {
        WatchPicture(Modifier.align(Alignment.CenterHorizontally).padding(bottom = 20.dp))
        T(stringResource(title), size = 16.sp)
        T(stringResource(body), size = 13.sp, color = pal.t2, quiet = true, modifier = Modifier.padding(top = 6.dp))
        Row(Modifier.fillMaxWidth().padding(top = 14.dp), horizontalArrangement = Arrangement.End) {
            when (offer) {
                WatchOffer.ASK, WatchOffer.FAILED -> {
                    T(
                        stringResource(R.string.watch_later), size = 14.sp, color = pal.t3, quiet = true,
                        modifier = Modifier.clickable(role = Role.Button, onClick = onDismiss).padding(12.dp),
                    )
                    T(
                        stringResource(if (offer == WatchOffer.ASK) R.string.watch_go else R.string.watch_again), size = 14.sp,
                        modifier = Modifier.clickable(role = Role.Button, onClick = onInstall).padding(12.dp),
                    )
                }
                WatchOffer.OPENING -> T(
                    stringResource(R.string.watch_opening), size = 14.sp, color = pal.t3, quiet = true,
                    modifier = Modifier.padding(12.dp),
                )
                WatchOffer.OPENED -> T(
                    stringResource(R.string.ok), size = 14.sp,
                    modifier = Modifier.clickable(role = Role.Button, onClick = onDismiss).padding(12.dp),
                )
            }
        }
    }
}

/** A round watch with Seogi's record key on it, as the watch app looks. */
@Composable
private fun WatchPicture(modifier: Modifier = Modifier) {
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.width(46.dp).height(14.dp).clip(RoundedCornerShape(topStart = 7.dp, topEnd = 7.dp)).background(pal.line))
        Box(
            Modifier.size(92.dp).clip(CircleShape).background(Color(0xFF191512)).border(2.dp, pal.t3, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Image(
                painterResource(R.drawable.ic_mark), contentDescription = null,
                colorFilter = ColorFilter.tint(Color(0xFFEDE8DF)), modifier = Modifier.size(62.dp),
            )
        }
        Box(Modifier.width(46.dp).height(14.dp).clip(RoundedCornerShape(bottomStart = 7.dp, bottomEnd = 7.dp)).background(pal.line))
    }
}
