package io.github.lokimdj.seogi.wear

import androidx.concurrent.futures.CallbackToFutureAdapter
import androidx.wear.protolayout.ActionBuilders
import androidx.wear.protolayout.ColorBuilders.argb
import androidx.wear.protolayout.DimensionBuilders.dp
import androidx.wear.protolayout.DimensionBuilders.expand
import androidx.wear.protolayout.LayoutElementBuilders
import androidx.wear.protolayout.ModifiersBuilders
import androidx.wear.protolayout.ResourceBuilders
import androidx.wear.protolayout.TimelineBuilders
import androidx.wear.tiles.RequestBuilders
import androidx.wear.tiles.TileBuilders
import androidx.wear.tiles.TileService
import com.google.common.util.concurrent.ListenableFuture

/**
 * The tile: Seogi's mark as one key, red while recording. Tapping it opens the watch's screen and starts the
 * recording there (a microphone may only start with the app in front); while
 * recording, the same key stops it.
 */
class RecordTile : TileService() {
    override fun onTileRequest(requestParams: RequestBuilders.TileRequest): ListenableFuture<TileBuilders.Tile> =
        CallbackToFutureAdapter.getFuture { done ->
            done.set(tile(WatchRecorder.state.value is WatchState.Recording))
            "seogi tile"
        }

    override fun onTileResourcesRequest(requestParams: RequestBuilders.ResourcesRequest): ListenableFuture<ResourceBuilders.Resources> =
        CallbackToFutureAdapter.getFuture { done ->
            done.set(
                ResourceBuilders.Resources.Builder()
                    .setVersion(RESOURCES)
                    .addIdToImageMapping(
                        MARK,
                        ResourceBuilders.ImageResource.Builder()
                            .setAndroidResourceByResId(
                                ResourceBuilders.AndroidImageResourceByResId.Builder().setResourceId(R.drawable.ic_mark).build(),
                            )
                            .build(),
                    )
                    .build(),
            )
            "seogi tile resources"
        }

    private fun tile(recording: Boolean): TileBuilders.Tile {
        val open = ActionBuilders.LaunchAction.Builder()
            .setAndroidActivity(
                ActionBuilders.AndroidActivity.Builder()
                    .setPackageName(packageName)
                    .setClassName(MainActivity::class.java.name)
                    .addKeyToExtraMapping(
                        MainActivity.EXTRA_DO,
                        ActionBuilders.AndroidStringExtra.Builder()
                            .setValue(if (recording) MainActivity.DO_STOP else MainActivity.DO_START)
                            .build(),
                    )
                    .build(),
            )
            .build()
        // Seogi's mark as the key: paper while idle, red while it records.
        val key = LayoutElementBuilders.Box.Builder()
            .setWidth(dp(KEY))
            .setHeight(dp(KEY))
            .setModifiers(
                ModifiersBuilders.Modifiers.Builder()
                    .setClickable(ModifiersBuilders.Clickable.Builder().setId("key").setOnClick(open).build())
                    .setSemantics(
                        ModifiersBuilders.Semantics.Builder()
                            .setContentDescription(getString(if (recording) R.string.stop else R.string.start))
                            .build(),
                    )
                    .build(),
            )
            .addContent(
                LayoutElementBuilders.Image.Builder()
                    .setResourceId(MARK)
                    .setWidth(dp(KEY))
                    .setHeight(dp(KEY))
                    .setColorFilter(
                        LayoutElementBuilders.ColorFilter.Builder()
                            .setTint(argb(if (recording) RED else PAPER))
                            .build(),
                    )
                    .build(),
            )
        val root = LayoutElementBuilders.Box.Builder()
            .setWidth(expand())
            .setHeight(expand())
            .addContent(key.build())
            .build()
        return TileBuilders.Tile.Builder()
            .setResourcesVersion(RESOURCES)
            .setTileTimeline(TimelineBuilders.Timeline.fromLayoutElement(root))
            .build()
    }

    private companion object {
        const val RESOURCES = "2"
        const val MARK = "mark"
        const val KEY = 112f
        const val RED = 0xFFE64537.toInt()
        const val PAPER = 0xFFF2F0ED.toInt()
    }
}
