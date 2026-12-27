package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.lokimdj.seogi.ComputerApp
import io.github.lokimdj.seogi.R

/** What the phone has allowed so far. */
data class Perms(val mic: Boolean, val notifications: Boolean, val calendar: Boolean)

/**
 * The minutes come from the computer (#232). First, before anything is asked
 * ("다음"), and again as the guide every line about the computer opens
 * ("닫기", [onClose]): why a computer; getting Seogi for it, by sending this
 * address to the computer (copying comes before opening it here, where
 * nothing can be installed); and keeping it on, with the account it must
 * connect.
 */
@Composable
fun ComputerIntro(
    account: String?,
    onGetComputer: () -> Unit,
    onCopyComputer: () -> Unit,
    onNext: () -> Unit = {},
    /** Set for the guide: a "닫기" at the top instead of "다음" at the bottom. */
    onClose: (() -> Unit)? = null,
) {
    Column(Modifier.fillMaxSize().padding(horizontal = Gutter)) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
            Spacer(Modifier.height(10.dp))
            if (onClose != null) BackBar(null, onClose, back = stringResource(R.string.guide_close)) else BrandBar()
            Spacer(Modifier.height(22.dp))
            T(stringResource(R.string.onb_computer_title), size = 23.sp, title = true, letterSpacing = (-0.025).em, lineHeight = 1.3f)
            T(
                stringResource(R.string.onb_computer_lead), size = 14.sp, color = pal.t2, quiet = true,
                modifier = Modifier.padding(top = 14.dp),
            )
            T(
                stringResource(R.string.onb_computer_need), size = 14.sp, modifier = Modifier.padding(top = 12.dp, bottom = 22.dp),
            )
            Label(stringResource(R.string.set_computer_app))
            Hairline()
            T(
                stringResource(R.string.guide_get_how), size = 12.5.sp, color = pal.t2, quiet = true,
                modifier = Modifier.padding(top = 12.dp),
            )
            T(ComputerApp.DOWNLOAD_URL, size = 13.5.sp, modifier = Modifier.padding(top = 6.dp))
            Row(Modifier.padding(top = 4.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                T(
                    stringResource(R.string.set_copy_link), size = 13.5.sp, color = pal.t1,
                    modifier = Modifier.clickable(role = Role.Button, onClick = onCopyComputer).padding(vertical = 8.dp).padding(end = 20.dp),
                )
                T(
                    "${stringResource(R.string.guide_open_here)} ↗", size = 12.5.sp, color = pal.t3, quiet = true,
                    modifier = Modifier.clickable(role = Role.Button, onClick = onGetComputer).padding(vertical = 8.dp),
                )
            }
            Spacer(Modifier.height(12.dp))
            Label(stringResource(R.string.guide_keep_on))
            Hairline()
            Point(stringResource(R.string.guide_at_login))
            Point(stringResource(R.string.guide_sleep))
            Point(
                if (account != null) stringResource(R.string.guide_account, account.ifEmpty { "Google" })
                else stringResource(R.string.guide_account_none),
            )
            T(
                stringResource(R.string.guide_already), size = 11.5.sp, color = pal.t3, quiet = true,
                modifier = Modifier.padding(top = 14.dp, bottom = 16.dp),
            )
        }
        if (onClose == null) {
            Row(Modifier.fillMaxWidth().padding(top = 18.dp, bottom = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Spacer(Modifier.weight(1f))
                ArrowKey(stringResource(R.string.onb_next), bright = true, onClick = onNext)
            }
        }
    }
}

/** One thing to do, under a label of the guide. */
@Composable
private fun Point(text: String) {
    Row(Modifier.padding(top = 10.dp)) {
        T("·", size = 13.5.sp, color = pal.t3, modifier = Modifier.width(14.dp))
        T(text, size = 13.5.sp, modifier = Modifier.weight(1f))
    }
}

/**
 * First run, A: the four questions on one sheet, each with one line on why.
 * "시작하기" is bright once the microphone is allowed, the one thing a
 * recording cannot do without; pressed before that, it asks for it. Without
 * notifications Android records all the same and only hides the line that
 * says so; without a login the recordings stay on the phone.
 */
@Composable
fun OnboardingScreen(
    perms: Perms,
    account: String?,
    onMic: () -> Unit,
    onNotifications: () -> Unit,
    onCalendar: () -> Unit,
    onLogin: () -> Unit,
    loginMessage: String?,
    onStart: () -> Unit,
    /** Opens the guide to the computer's Seogi: back to the first page (#232). */
    onWhyComputer: () -> Unit = {},
) {
    val signedIn = account != null
    val done = listOf(perms.mic, perms.notifications, perms.calendar, signedIn).count { it }
    Column(Modifier.fillMaxSize().padding(horizontal = Gutter)) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
            Spacer(Modifier.height(10.dp))
            BrandBar()
            Spacer(Modifier.height(22.dp))
            T(stringResource(R.string.onb_title), size = 23.sp, title = true, letterSpacing = (-0.025).em, lineHeight = 1.3f)
            T(
                stringResource(R.string.onb_lead), size = 12.5.sp, color = pal.t3, quiet = true,
                modifier = Modifier.padding(top = 10.dp, bottom = 22.dp),
            )
            Hairline()
            StepLine(stringResource(R.string.onb_mic), allowWord(perms.mic), stringResource(R.string.onb_mic_why), perms.mic, onMic)
            Hairline()
            StepLine(
                stringResource(R.string.onb_notif), allowWord(perms.notifications),
                stringResource(R.string.onb_notif_why), perms.notifications, onNotifications, tag = stringResource(R.string.onb_optional),
            )
            Hairline()
            StepLine(
                stringResource(R.string.onb_cal), allowWord(perms.calendar), stringResource(R.string.onb_cal_why),
                perms.calendar, onCalendar, tag = stringResource(R.string.onb_optional),
            )
            Hairline()
            StepLine(
                stringResource(R.string.onb_drive),
                if (signedIn) account!!.ifEmpty { stringResource(R.string.allowed) } else stringResource(R.string.login),
                stringResource(R.string.onb_drive_why), signedIn, onLogin,
            )
            if (loginMessage != null) {
                T(loginMessage, size = 12.5.sp, color = pal.rt, modifier = Modifier.padding(bottom = 12.dp))
            }
            Hairline()
            T(
                "${stringResource(R.string.onb_why_computer)} ›", size = 12.5.sp, color = pal.t2,
                modifier = Modifier.clickable(role = Role.Button, onClick = onWhyComputer).padding(top = 14.dp, bottom = 4.dp, end = 16.dp),
            )
            T(
                stringResource(R.string.onb_dictation_later), size = 11.5.sp, color = pal.t3, quiet = true,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
        Row(Modifier.fillMaxWidth().padding(top = 18.dp, bottom = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            T(stringResource(R.string.onb_done_count, done), size = 12.5.sp, color = pal.t3, quiet = true)
            Spacer(Modifier.weight(1f))
            ArrowKey(stringResource(R.string.onb_start), bright = perms.mic, onClick = if (perms.mic) onStart else onMic)
        }
    }
}

@Composable
private fun allowWord(ok: Boolean) = stringResource(if (ok) R.string.allowed else R.string.allow)
