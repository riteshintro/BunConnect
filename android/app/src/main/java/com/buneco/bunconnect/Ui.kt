package com.buneco.bunconnect

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import java.text.DateFormat
import java.util.Calendar
import kotlin.math.roundToInt

// ---------------------------------------------------------------- theme: apps/app/src/index.css (shadcn zinc)

private val LightColors = lightColorScheme(
    primary = Color(0xFF18181B), onPrimary = Color(0xFFFAFAFA),
    secondary = Color(0xFFF4F4F5), onSecondary = Color(0xFF18181B),
    secondaryContainer = Color(0xFFF4F4F5), onSecondaryContainer = Color(0xFF18181B),
    background = Color.White, onBackground = Color(0xFF09090B),
    surface = Color.White, onSurface = Color(0xFF09090B),
    surfaceVariant = Color(0xFFF4F4F5), onSurfaceVariant = Color(0xFF71717B),
    surfaceContainerLow = Color.White, surfaceContainer = Color.White, surfaceContainerHigh = Color.White,
    surfaceContainerHighest = Color(0xFFF4F4F5),
    inverseSurface = Color(0xFF18181B), inverseOnSurface = Color(0xFFFAFAFA), inversePrimary = Color(0xFFE4E4E7),
    outline = Color(0xFFE4E4E7), outlineVariant = Color(0xFFE4E4E7),
    error = Color(0xFFE7000B), onError = Color.White,
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFFE4E4E7), onPrimary = Color(0xFF18181B),
    secondary = Color(0xFF27272A), onSecondary = Color(0xFFFAFAFA),
    secondaryContainer = Color(0xFF27272A), onSecondaryContainer = Color(0xFFFAFAFA),
    background = Color(0xFF09090B), onBackground = Color(0xFFFAFAFA),
    surface = Color(0xFF09090B), onSurface = Color(0xFFFAFAFA),
    surfaceVariant = Color(0xFF27272A), onSurfaceVariant = Color(0xFF9F9FA9),
    surfaceContainerLow = Color(0xFF18181B), surfaceContainer = Color(0xFF18181B), surfaceContainerHigh = Color(0xFF18181B),
    surfaceContainerHighest = Color(0xFF27272A),
    inverseSurface = Color(0xFFF4F4F5), inverseOnSurface = Color(0xFF18181B), inversePrimary = Color(0xFF18181B),
    outline = Color(0x1AFFFFFF), outlineVariant = Color(0x1AFFFFFF),
    error = Color(0xFFFF6467), onError = Color.White,
)

@Composable
fun BuncTheme(dark: Boolean, content: @Composable () -> Unit) {
    val colors = if (dark) DarkColors else LightColors
    // Text and icons with no color of their own take LocalContentColor, which is black until a Surface sets
    // it, and the screens draw on plain backgrounds: without this they are black on black in dark mode.
    MaterialTheme(colorScheme = colors) { CompositionLocalProvider(LocalContentColor provides colors.onBackground, content = content) }
}

val cs: ColorScheme @Composable get() = MaterialTheme.colorScheme
val ColorScheme.dark get() = background != Color.White
/** Text and icons that say less. */
val ColorScheme.mutedFg get() = onSurfaceVariant
val ColorScheme.muted get() = surfaceVariant
val ColorScheme.card get() = surfaceContainerLow
val ColorScheme.green get() = if (dark) Color(0xFF05DF72) else Color(0xFF00A63E)
val ColorScheme.blue get() = if (dark) Color(0xFFBEDBFF) else Color(0xFF1447E6)
val Blue500 = Color(0xFF2B7FFF)
val Green500 = Color(0xFF00C950)
val Red600 = Color(0xFFE7000B)

/** A Lucide icon (Icons.kt) from its path data: 24 x 24, 2-wide round strokes, tinted by Icon. */
fun icon(vararg d: String): ImageVector =
    ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f).apply {
        for (p in d) addPath(
            addPathNodes(p), fill = null, stroke = SolidColor(Color.Black), strokeLineWidth = 2f,
            strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
        )
    }.build()

// ---------------------------------------------------------------- formatting: apps/app/src/lib

fun fmtBytes(bytes: Number): String {
    val units = listOf("B", "KB", "MB", "GB", "TB")
    var n = bytes.toDouble()
    var i = 0
    while (n >= 1024 && i < units.size - 1) {
        n /= 1024
        i++
    }
    return "${if (i > 0 && n < 10) String.format(java.util.Locale.ROOT, "%.1f", n) else n.roundToInt().toString()} ${units[i]}"
}

/** "1 file", "3 files". */
fun plural(n: Int, word: String) = "$n $word${if (n == 1) "" else "s"}"

/** "Today", "Yesterday" or a short date, for grouping. */
fun dayLabel(at: Long): String {
    val d = Calendar.getInstance().apply { timeInMillis = at }
    val today = Calendar.getInstance()
    fun same(a: Calendar, b: Calendar) = a.get(Calendar.YEAR) == b.get(Calendar.YEAR) && a.get(Calendar.DAY_OF_YEAR) == b.get(Calendar.DAY_OF_YEAR)
    if (same(d, today)) return "Today"
    if (same(d, (today.clone() as Calendar).apply { add(Calendar.DAY_OF_YEAR, -1) })) return "Yesterday"
    val skeleton = if (d.get(Calendar.YEAR) == today.get(Calendar.YEAR)) "dMMM" else "dMMMy"
    return android.text.format.DateFormat.format(android.text.format.DateFormat.getBestDateTimePattern(java.util.Locale.getDefault(), skeleton), d).toString()
}

fun clock(at: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(java.util.Date(at))

// ---------------------------------------------------------------- building blocks (shadcn look)

enum class Kind { Primary, Outline, Ghost, Secondary, Destructive }

@Composable
fun Btn(
    text: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: Kind = Kind.Primary,
    icon: ImageVector? = null,
    enabled: Boolean = true,
    height: Dp = 40.dp,
    fontSize: TextUnit = 14.sp,
    shape: RoundedCornerShape = RoundedCornerShape(10.dp),
    color: Color? = null,
) {
    val (bg, fg) = when (kind) {
        Kind.Primary -> cs.primary to cs.onPrimary
        Kind.Secondary -> cs.muted to cs.onSurface
        Kind.Destructive -> cs.error to Color.White
        else -> Color.Transparent to (color ?: cs.onSurface)
    }
    Surface(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.defaultMinSize(minHeight = height).alpha(if (enabled) 1f else 0.5f),
        shape = shape,
        color = bg,
        contentColor = fg,
        border = if (kind == Kind.Outline) BorderStroke(1.dp, cs.outline) else null,
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            icon?.let { Icon(it, null, Modifier.size(16.dp)) }
            text?.let { Text(it, fontSize = fontSize, fontWeight = FontWeight.Medium, textAlign = TextAlign.Center) }
        }
    }
}

@Composable
fun IconBtn(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    size: Dp = 44.dp,
    iconSize: Dp = 20.dp,
    tint: Color = cs.onSurface,
    background: Color = Color.Transparent,
    shape: RoundedCornerShape = RoundedCornerShape(10.dp),
) {
    Box(
        modifier.size(size).clip(shape).background(background)
            .clickable(enabled = enabled, onClickLabel = label, role = Role.Button, onClick = onClick)
            .alpha(if (enabled) 1f else 0.5f),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, label, Modifier.size(iconSize), tint = tint) }
}

@Composable
fun Muted(text: String, modifier: Modifier = Modifier, size: TextUnit = 12.sp, align: TextAlign? = null, maxLines: Int = Int.MAX_VALUE, color: Color = cs.mutedFg) =
    Text(text, modifier, color = color, fontSize = size, textAlign = align, maxLines = maxLines, overflow = TextOverflow.Ellipsis, lineHeight = size * 1.4)

@Composable
fun SectionLabel(text: String, action: @Composable (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text.uppercase(), Modifier.weight(1f), color = cs.mutedFg, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.5.sp)
        action?.invoke()
    }
}

@Composable
fun Badge(n: Int?, modifier: Modifier = Modifier) {
    if (n == null || n <= 0) return
    Text(
        if (n > 99) "99+" else "$n",
        modifier.defaultMinSize(minWidth = 20.dp).clip(CircleShape).background(Red600).padding(horizontal = 6.dp),
        color = Color.White, fontSize = 11.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center, lineHeight = 20.sp,
    )
}

/** A bordered, rounded group (a card); GroupRows in it draw the lines between them. */
@Composable
fun Group(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(
    modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).border(1.dp, cs.outline, RoundedCornerShape(16.dp)).background(cs.card),
    content = content,
)

/** A row in a Group: a line above it unless it's the first. */
@Composable
fun GroupRow(first: Boolean = false, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    if (!first) HorizontalDivider(color = cs.outline)
    Row(
        modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        content = content,
    )
}

@Composable
fun BuncSwitch(checked: Boolean, onChange: (Boolean) -> Unit, enabled: Boolean = true) = Switch(
    checked, onChange, enabled = enabled,
    colors = SwitchDefaults.colors(
        checkedThumbColor = cs.onPrimary, checkedTrackColor = cs.primary,
        uncheckedThumbColor = cs.background, uncheckedTrackColor = cs.outline.let { if (cs.dark) Color(0xFF3F3F46) else Color(0xFFE4E4E7) },
        uncheckedBorderColor = Color.Transparent,
    ),
)

/** Title and optional line under it, with a switch: the whole row toggles it. */
@Composable
fun SwitchRow(title: String, sub: String?, checked: Boolean, onChange: (Boolean) -> Unit, first: Boolean = false, icon: ImageVector? = null) {
    GroupRow(first, Modifier.clickable(role = Role.Switch) { onChange(!checked) }) {
        icon?.let { Icon(it, null, Modifier.size(20.dp), tint = cs.mutedFg) }
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            sub?.let { Muted(it) }
        }
        BuncSwitch(checked, onChange)
    }
}

/** A switch with a label after it (no group). */
@Composable
fun LabeledSwitch(label: String, checked: Boolean, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Switch) { onChange(!checked) }.padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        BuncSwitch(checked, onChange)
        Text(label, fontSize = 14.sp)
    }
}

/** Two to four choices side by side (shadcn tabs look). */
@Composable
fun Seg(options: List<Pair<String, String>>, selected: String, onSelect: (String) -> Unit, modifier: Modifier = Modifier, height: Dp = 36.dp, icons: Map<String, ImageVector> = emptyMap()) {
    Row(modifier.clip(RoundedCornerShape(12.dp)).background(cs.muted).padding(4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for ((id, label) in options) {
            val on = id == selected
            Row(
                Modifier.weight(1f).heightIn(min = height).clip(RoundedCornerShape(8.dp))
                    .background(if (on) cs.background else Color.Transparent)
                    .clickable(role = Role.Tab) { onSelect(id) },
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                icons[id]?.let { Icon(it, null, Modifier.size(16.dp), tint = if (on) cs.onSurface else cs.mutedFg) }
                Text(label, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = if (on) cs.onSurface else cs.mutedFg, maxLines = 1)
            }
        }
    }
}

@Composable
fun Field(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    singleLine: Boolean = true,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else 6,
    keyboard: KeyboardOptions = KeyboardOptions.Default,
    actions: KeyboardActions = KeyboardActions.Default,
    textStyle: androidx.compose.ui.text.TextStyle = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp),
    shape: RoundedCornerShape = RoundedCornerShape(10.dp),
    enabled: Boolean = true,
    visual: VisualTransformation = VisualTransformation.None,
) = OutlinedTextField(
    value, onChange, modifier, enabled = enabled, singleLine = singleLine, minLines = minLines, maxLines = maxLines,
    placeholder = { Text(placeholder, color = cs.mutedFg, fontSize = textStyle.fontSize, maxLines = 1, overflow = TextOverflow.Ellipsis) },
    keyboardOptions = keyboard, keyboardActions = actions, textStyle = textStyle, shape = shape, visualTransformation = visual,
    colors = OutlinedTextFieldDefaults.colors(unfocusedBorderColor = cs.outline, focusedBorderColor = cs.mutedFg),
)

/** Keyboard for typing on a PC: no capitals or corrections of its own. */
val RawKeys = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Text, capitalization = androidx.compose.ui.text.input.KeyboardCapitalization.None)

/** A centered dialog: title, optional description, then the content (buttons included). */
@Composable
fun Modal(
    onDismiss: () -> Unit,
    title: String,
    desc: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            Modifier.padding(16.dp).widthIn(max = 520.dp).fillMaxWidth(),
            shape = RoundedCornerShape(16.dp),
            color = cs.background,
            border = BorderStroke(1.dp, cs.outline),
        ) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Text(title, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, lineHeight = 22.sp)
                desc?.let { Muted(it, size = 14.sp) }
                content()
            }
        }
    }
}

/** Dialog buttons as on a phone: full width, stacked, the main one first. */
@Composable
fun ModalButtons(content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp), content = content)

/** A screen over everything below it, with Back. */
@Composable
fun FullScreen(onBack: () -> Unit, modifier: Modifier = Modifier, background: Color = cs.background, content: @Composable ColumnScope.() -> Unit) {
    BackHandler(onBack = onBack)
    Column(
        Modifier.fillMaxSize().background(background).pointerInput(Unit) {} // nothing reaches the screens below
            .windowInsetsPadding(WindowInsets.safeDrawing).then(modifier),
        content = content,
    )
}

/** The yes/no question Model.ask is waiting on (Tauri's ask() in the React app). */
@Composable
fun AskDialog(a: Model.Ask) {
    AlertDialog(
        onDismissRequest = { a.answer(false) },
        title = a.title?.let { { Text(it) } },
        text = { Text(a.text) },
        confirmButton = { TextButton({ a.answer(true) }) { Text(a.ok, color = if (a.danger) cs.error else cs.primary) } },
        dismissButton = { TextButton({ a.answer(false) }) { Text(a.cancel, color = cs.onSurface) } },
        containerColor = cs.background,
    )
}

/** A QR code from the core's SVG (qrcode crate: one dark path in a square viewBox). */
@Composable
fun Qr(svg: String, modifier: Modifier = Modifier) {
    val (n, path) = remember(svg) {
        val n = Regex("viewBox=\"0 0 (\\d+) \\d+\"").find(svg)?.groupValues?.get(1)?.toFloat() ?: 1f
        val d = Regex("d=\"([^\"]*)\"").findAll(svg).lastOrNull()?.groupValues?.get(1) ?: ""
        n to PathParser().parsePathString(d).toPath()
    }
    Box(modifier.clip(RoundedCornerShape(8.dp)).background(Color.White).padding(8.dp)) {
        Canvas(Modifier.fillMaxWidth().aspectRatio(1f)) {
            scale(size.width / n, size.height / n, pivot = Offset.Zero) { drawPath(path, Color.Black) }
        }
    }
}

@Composable
fun Mono(text: String, size: TextUnit, modifier: Modifier = Modifier, spacing: TextUnit = 0.1.em(size)) =
    Text(text, modifier, fontFamily = FontFamily.Monospace, fontSize = size, fontWeight = FontWeight.SemiBold, letterSpacing = spacing, textAlign = TextAlign.Center)

private fun Double.em(size: TextUnit) = (size.value * this).sp

@Composable
fun Gap(h: Dp = 8.dp) = Spacer(Modifier.size(h))

@Composable
fun HGap(w: Dp) = Spacer(Modifier.width(w))
