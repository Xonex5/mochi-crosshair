import QtQuick
import qs.island

// The control center's crosshair page: on or off, its shape, its size, its
// color, where it sits and on which screen. Every change shows on screen at
// once and is kept; Reset brings back the default look in the center.
Item {
    id: root

    property var payload: null
    readonly property bool available: payload?.available ?? false
    readonly property var limits: payload?.limits ?? ({})
    readonly property string style: payload?.style ?? "cross"
    readonly property string color: payload?.color ?? "#00ff00"
    readonly property var swatches: ["#00ff00", "#ff0000", "#ffff00", "#00ffff", "#ff00ff", "#ff8000", "#ffffff", "#000000"]

    function run(action, args) {
        Daemon.command("crosshair", action, args);
    }

    implicitHeight: available ? column.implicitHeight : 60

    Text {
        anchors.centerIn: parent
        visible: !root.available
        width: parent.width
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.WordWrap
        text: root.payload?.problem ?? "The crosshair can't show: the compositor has no layer shell"
        color: Theme.muted
        font.pixelSize: Theme.textBody
        font.family: Theme.fontFamily
    }

    Column {
        id: column

        visible: root.available
        width: parent.width
        spacing: Theme.spaceSmall

        PanelHeader {
            width: parent.width
            title: root.payload?.visible ? "Crosshair is on" : "Crosshair is off"
            icon: "gps_fixed"
            iconColor: root.payload?.visible ? Theme.accent : Theme.muted

            Switch {
                anchors.verticalCenter: parent.verticalCenter
                checked: root.payload?.visible ?? false
                onToggled: root.run("toggle", [])
            }
        }

        // The crosshair's own pixels, enlarged: the panel covers the screen's
        // center while it's open. Grey, so a black outline and white both show.
        Rectangle {
            id: preview

            readonly property int side: root.payload?.preview_side ?? 33
            readonly property int zoom: Math.max(1, Math.min(6, Math.floor(height / side)))

            visible: (root.payload?.preview ?? "") !== ""
            width: parent.width
            height: 150
            radius: Theme.radiusField
            color: "#4a4a4f"

            Image {
                anchors.centerIn: parent
                width: preview.side * preview.zoom
                height: preview.side * preview.zoom
                source: root.payload?.preview ? `file://${root.payload.preview}` : ""
                smooth: false
                mipmap: false
                cache: false
            }
        }

        SectionLabel {
            topPadding: 4
            text: "Shape"
        }

        Segmented {
            width: parent.width
            options: [
                {
                    "value": "cross",
                    "label": "Cross"
                },
                {
                    "value": "t",
                    "label": "T"
                },
                {
                    "value": "x",
                    "label": "X"
                },
                {
                    "value": "circle",
                    "label": "Circle"
                },
                {
                    "value": "dot",
                    "label": "Dot"
                }
            ]
            current: root.style
            onPicked: value => root.run("style", [value])
        }

        SwitchRow {
            visible: root.style !== "dot"
            width: parent.width
            icon: "fiber_manual_record"
            title: "Center dot"
            subtitle: "A dot in the middle, as thick as the lines"
            checked: root.payload?.dot ?? false
            onToggled: checked => root.run("dot", [checked ? "on" : "off"])
        }

        ValueRow {
            visible: root.style !== "dot"
            width: parent.width
            icon: "straighten"
            label: root.style === "circle" ? "Radius" : "Length"
            minimum: root.limits.size?.[0] ?? 0
            maximum: root.limits.size?.[1] ?? 64
            value: root.payload?.size ?? 8
            reset: 8
            onMoved: value => root.run("size", [`${value}`])
        }

        ValueRow {
            width: parent.width
            icon: "line_weight"
            label: "Thickness"
            minimum: root.limits.thickness?.[0] ?? 1
            maximum: root.limits.thickness?.[1] ?? 10
            value: root.payload?.thickness ?? 2
            reset: 2
            onMoved: value => root.run("thickness", [`${value}`])
        }

        ValueRow {
            visible: root.style !== "dot" && root.style !== "circle"
            width: parent.width
            icon: "space_bar"
            label: "Gap"
            minimum: root.limits.gap?.[0] ?? 0
            maximum: root.limits.gap?.[1] ?? 32
            value: root.payload?.gap ?? 4
            reset: 4
            onMoved: value => root.run("gap", [`${value}`])
        }

        ValueRow {
            width: parent.width
            icon: "border_outer"
            label: "Outline"
            minimum: root.limits.outline?.[0] ?? 0
            maximum: root.limits.outline?.[1] ?? 4
            value: root.payload?.outline ?? 1
            reset: 1
            onMoved: value => root.run("outline", [`${value}`])
        }

        ValueRow {
            width: parent.width
            icon: "opacity"
            label: "Opacity"
            suffix: "%"
            minimum: root.limits.opacity?.[0] ?? 10
            maximum: root.limits.opacity?.[1] ?? 100
            value: root.payload?.opacity ?? 100
            reset: 100
            onMoved: value => root.run("opacity", [`${value}`])
        }

        SectionLabel {
            topPadding: 4
            text: "Color"
        }

        // A few colors to pick at once.
        Row {
            spacing: Theme.spaceSmall

            Repeater {
                model: root.swatches

                Rectangle {
                    id: swatch

                    required property string modelData
                    readonly property bool picked: root.color.toLowerCase() === modelData

                    width: 30
                    height: 30
                    radius: 15
                    color: modelData
                    border.width: picked ? 3 : 1
                    border.color: picked ? Theme.accent : Theme.muted

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.run("color", [swatch.modelData])
                    }
                }
            }
        }

        // Any hue, at full strength.
        Rectangle {
            width: parent.width
            height: Theme.rowHeight
            radius: Theme.radiusField
            color: Theme.surface

            Row {
                anchors.fill: parent
                anchors.leftMargin: Theme.spaceSmall
                anchors.rightMargin: Theme.spaceSmall
                spacing: Theme.spaceSmall

                Rectangle {
                    id: current

                    anchors.verticalCenter: parent.verticalCenter
                    width: 22
                    height: 22
                    radius: 11
                    color: root.color
                    border.width: 1
                    border.color: Theme.muted
                }

                Text {
                    id: hueLabel

                    anchors.verticalCenter: parent.verticalCenter
                    width: 72
                    text: "Hue"
                    color: Theme.foreground
                    font.pixelSize: Theme.textBody
                    font.family: Theme.fontFamily
                }

                Slider {
                    id: hue

                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - current.width - hueLabel.width - hex.width - Theme.spaceSmall * 3
                    thickness: 6
                    value: Math.max(0, Qt.color(root.color).hsvHue)
                    onMoved: value => root.run("color", [Qt.hsva(Math.min(value, 0.999), 1, 1, 1).toString()])
                    onReleased: value => root.run("color", [Qt.hsva(Math.min(value, 0.999), 1, 1, 1).toString()])
                }

                // The hex code, to type one in: Enter or leaving the field
                // applies it, and a code that isn't six hex digits goes back.
                Rectangle {
                    id: hex

                    anchors.verticalCenter: parent.verticalCenter
                    width: 84
                    height: 28
                    radius: Theme.radiusField
                    color: field.activeFocus ? Theme.raised : "transparent"
                    border.width: 1
                    border.color: field.activeFocus ? Theme.accent : (area.containsMouse ? Theme.border : "transparent")

                    MouseArea {
                        id: area

                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.IBeamCursor
                        onClicked: field.forceActiveFocus()
                    }

                    TextInput {
                        id: field

                        function apply() {
                            const code = text.trim();
                            if (/^#?[0-9a-fA-F]{6}$/.test(code))
                                root.run("color", [code.startsWith("#") ? code : `#${code}`]);
                            else
                                text = root.color;
                        }

                        anchors.fill: parent
                        anchors.leftMargin: Theme.spaceSmall
                        anchors.rightMargin: Theme.spaceSmall
                        verticalAlignment: TextInput.AlignVCenter
                        horizontalAlignment: TextInput.AlignHCenter
                        text: root.color
                        maximumLength: 7
                        validator: RegularExpressionValidator {
                            regularExpression: /#?[0-9a-fA-F]{0,6}/
                        }
                        color: activeFocus ? Theme.foreground : Theme.muted
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.onAccent
                        font.pixelSize: Theme.textCaption
                        font.family: Theme.fontFamily
                        selectByMouse: true
                        clip: true
                        onActiveFocusChanged: {
                            if (activeFocus)
                                selectAll();
                            else
                                // Follows the color again, from the swatches or the
                                // hue, once the edit's signals are done: sooner, a
                                // late editingFinished would send the old color.
                                Qt.callLater(() => field.text = Qt.binding(() => root.color));
                        }
                        // Enter leaves the field; editingFinished applies it.
                        onAccepted: focus = false
                        onEditingFinished: apply()
                    }
                }
            }
        }

        SectionLabel {
            topPadding: 4
            text: "Position"
        }

        ValueRow {
            width: parent.width
            icon: "swap_horiz"
            label: "Right"
            minimum: root.limits.offset?.[0] ?? -2000
            maximum: root.limits.offset?.[1] ?? 2000
            value: root.payload?.offset_x ?? 0
            reset: 0
            onMoved: value => root.run("position", [`${value}`, `${root.payload?.offset_y ?? 0}`])
        }

        ValueRow {
            width: parent.width
            icon: "swap_vert"
            label: "Down"
            minimum: root.limits.offset?.[0] ?? -2000
            maximum: root.limits.offset?.[1] ?? 2000
            value: root.payload?.offset_y ?? 0
            reset: 0
            onMoved: value => root.run("position", [`${root.payload?.offset_x ?? 0}`, `${value}`])
        }

        Segmented {
            width: parent.width
            options: [
                {
                    "value": "focused",
                    "label": "Focused screen"
                },
                {
                    "value": "all",
                    "label": "All"
                }
            ].concat((root.payload?.screens ?? []).map(name => ({
                        "value": name,
                        "label": name
                    })))
            current: root.payload?.screen ?? "focused"
            onPicked: value => root.run("screen", [value])
        }

        Row {
            spacing: Theme.spaceSmall
            topPadding: 4

            Button {
                text: "Center"
                icon: "filter_center_focus"
                onClicked: root.run("center", [])
            }

            Button {
                text: "Reset to default"
                icon: "restart_alt"
                onClicked: root.run("reset", [])
            }
        }
    }
}
