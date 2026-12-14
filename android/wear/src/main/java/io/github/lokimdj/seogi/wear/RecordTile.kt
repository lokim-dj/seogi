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
 * The tile: one red key. Tapping it opens the watch's screen and starts the
 * recording there (a microphone may only start with the app in front); while
 * recording, the key carries a square and stops it.
 */
class RecordTile : TileService() {
    override fun onTileRequest(requestParams: RequestBuilders.TileRequest): ListenableFuture<TileBuilders.Tile> =
        CallbackToFutureAdapter.getFuture { done ->
            done.set(tile(WatchRecorder.state.value is WatchState.Recording))
            "seogi tile"
        }

    override fun onTileResourcesRequest(requestParams: RequestBuilders.ResourcesRequest): ListenableFuture<ResourceBuilders.Resources> =
        CallbackToFutureAdapter.getFuture { done ->
            done.set(ResourceBuilders.Resources.Builder().setVersion(RESOURCES).build())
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
        val key = LayoutElementBuilders.Box.Builder()
            .setWidth(dp(KEY))
            .setHeight(dp(KEY))
            .setModifiers(
                ModifiersBuilders.Modifiers.Builder()
                    .setClickable(ModifiersBuilders.Clickable.Builder().setId("key").setOnClick(open).build())
                    .setBackground(
                        ModifiersBuilders.Background.Builder()
                            .setColor(argb(RED))
                            .setCorner(ModifiersBuilders.Corner.Builder().setRadius(dp(KEY / 2)).build())
                            .build(),
                    )
                    .setSemantics(
                        ModifiersBuilders.Semantics.Builder()
                            .setContentDescription(getString(if (recording) R.string.stop else R.string.start))
                            .build(),
                    )
                    .build(),
            )
        if (recording) {
            key.addContent(
                LayoutElementBuilders.Box.Builder()
                    .setWidth(dp(30f))
                    .setHeight(dp(30f))
                    .setModifiers(
                        ModifiersBuilders.Modifiers.Builder()
                            .setBackground(
                                ModifiersBuilders.Background.Builder()
                                    .setColor(argb(PAPER))
                                    .setCorner(ModifiersBuilders.Corner.Builder().setRadius(dp(6f)).build())
                                    .build(),
                            )
                            .build(),
                    )
                    .build(),
            )
        }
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
        const val RESOURCES = "1"
        const val KEY = 96f
        const val RED = 0xFFE64537.toInt()
        const val PAPER = 0xFFF2F0ED.toInt()
    }
}
