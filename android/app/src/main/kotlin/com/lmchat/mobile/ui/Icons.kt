package com.lmchat.mobile.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** Line drawings on a field of 24 by 24, as in the desktop app. */
object Icons {
    val Chat = icon("M4 5h16v11H9l-5 4z")
    val Translate = icon("M3 6h10M8 4v2M11 6c-1 4-4 7-7 8M5.5 9c1 2.5 3.5 4.5 6 5M12 20l4-9 4 9M13.4 17h5.2")
    val Settings = icon("M4 7h9M17 7h3M4 17h3M11 17h9M13 7a2 2 0 1 0 4 0a2 2 0 1 0 -4 0M7 17a2 2 0 1 0 4 0a2 2 0 1 0 -4 0")
    val Lock = icon("M7 11h10a2 2 0 0 1 2 2v5a2 2 0 0 1 -2 2H7a2 2 0 0 1 -2 -2v-5a2 2 0 0 1 2 -2zM8 11V8a4 4 0 0 1 8 0v3")
    val Menu = icon("M4 7h16M4 12h16M4 17h16")
    val Add = icon("M12 5v14M5 12h14")
    val Send = icon("M12 19V5M6 11l6-6 6 6")
    val Stop = icon("M8 8h8v8H8z")
    val Picture = icon("M5 5h14a1 1 0 0 1 1 1v12a1 1 0 0 1 -1 1H5a1 1 0 0 1 -1 -1V6a1 1 0 0 1 1 -1zM4 16l5-5 4 4 2-2 5 5M14.5 9.5h.01")
    val More = icon("M12 6h.01M12 12h.01M12 18h.01", width = 2.6f)
    val Close = icon("M6 6l12 12M18 6L6 18")
    val Back = icon("M19 12H5M11 6l-6 6 6 6")
    val Swap = icon("M7 8h12M16 5l3 3-3 3M17 16H5M8 13l-3 3 3 3")
    val History = icon("M4 12a8 8 0 1 0 3 -6.2M4 4v4h4M12 8v4l3 2")
    val Down = icon("M7 10l5 5 5-5")
    val Check = icon("M5 12.5l4.5 4.5L19 7.5")
    val Tune = icon("M6 4v8M6 16v4M12 4v3M12 11v9M18 4v10M18 18v2M4 14h4M10 9h4M16 16h4")

    private fun icon(path: String, width: Float = 1.8f): ImageVector =
        ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
            .addPath(
                pathData = addPathNodes(path),
                stroke = SolidColor(Color.Black),
                strokeLineWidth = width,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
            .build()
}
