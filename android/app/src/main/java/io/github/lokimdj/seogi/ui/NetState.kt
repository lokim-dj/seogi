package io.github.lokimdj.seogi.ui

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import io.github.lokimdj.seogi.data.Net

/** What the phone is connected to, kept up to date while the screen is there: the same test the upload queue waits on. */
@Composable
fun rememberNet(): State<Net> {
    val cm = LocalContext.current.getSystemService(ConnectivityManager::class.java)
    val net = remember { mutableStateOf(netOf(cm?.getNetworkCapabilities(cm.activeNetwork))) }
    DisposableEffect(cm) {
        val watch = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) { net.value = netOf(caps) }
            override fun onLost(network: Network) { net.value = Net.NONE }
        }
        cm?.registerDefaultNetworkCallback(watch)
        onDispose { cm?.unregisterNetworkCallback(watch) }
    }
    return net
}

private fun netOf(caps: NetworkCapabilities?): Net = when {
    caps == null || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) -> Net.NONE
    caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) -> Net.UNMETERED
    else -> Net.METERED
}
