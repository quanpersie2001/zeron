package sh.zeron.android.core

import android.content.Context
import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import kotlinx.coroutines.flow.MutableSharedFlow
import uniffi.zeron_core.CoreException

fun accountError(e: Throwable): String = when (e) {
    is CoreException.Closed -> "You're signed out."
    is CoreException.NotFound -> e.reason
    is CoreException.InvalidArgument -> e.reason
    is CoreException.HostUnavailable -> e.reason
    is CoreException.Unsupported -> e.reason
    is CoreException.HostException -> e.reason
    is CoreException.Network -> e.reason
    is CoreException.Auth -> e.reason
    is CoreException.Storage -> e.reason
    is CoreException.NotImplemented -> e.reason
    is CoreException.Internal -> e.reason
    else -> e.message ?: "Something went wrong."
}

class BrowserReturns {
    val links = MutableSharedFlow<Uri>(extraBufferCapacity = 8)
    val resumes = MutableSharedFlow<Unit>(extraBufferCapacity = 8)

    fun open(context: Context, url: String) {
        CustomTabsIntent.Builder().setShowTitle(true).build().launchUrl(context, Uri.parse(url))
    }

    companion object {
        const val SIGNED_IN = "zeron://signed-in"
    }
}
