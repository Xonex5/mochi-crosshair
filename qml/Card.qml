import QtQuick
import qs.island

// The control center's tile: the crosshair on or off, with its shape and
// color. A click shows or hides it; the heading opens the page to change it.
Item {
    id: root

    property var payload: null
    readonly property bool hidden: !(payload?.available ?? false)
    readonly property bool shown: payload?.visible ?? false
    readonly property var names: ({
            "cross": "Cross",
            "t": "T",
            "x": "X",
            "circle": "Circle",
            "dot": "Dot"
        })

    implicitHeight: Theme.rowHeight

    Tile {
        anchors.fill: parent
        vertical: false
        icon: "gps_fixed"
        title: "Crosshair"
        // Nothing is drawn while the overlay is down, whatever `visible` says.
        checked: root.shown && !root.hidden
        subtitle: root.hidden ? "Unavailable" : root.shown ? (root.names[root.payload?.style] ?? "On") : "Off"
        onClicked: Daemon.command("crosshair", "toggle", [])
    }
}
