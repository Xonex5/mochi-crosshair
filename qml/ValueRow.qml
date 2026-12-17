import QtQuick
import qs.island

// A whole number on a slider, laid out like SliderRow: an icon, a label, the
// slider and the value. A double click on the slider goes back to `reset`,
// a click on the icon too.
Rectangle {
    id: root

    property string icon: ""
    property string label: ""
    property int minimum: 0
    property int maximum: 100
    property int value: 0
    property int reset: 0
    property string suffix: " px"
    signal moved(int value)

    function toValue(number) {
        return (number - minimum) / Math.max(1, maximum - minimum);
    }

    function toNumber(fraction) {
        return Math.round(minimum + fraction * (maximum - minimum));
    }

    implicitWidth: 280
    implicitHeight: Theme.rowHeight
    radius: Theme.radiusField
    color: Theme.surface

    Row {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceSmall
        anchors.rightMargin: Theme.spaceSmall
        spacing: Theme.spaceSmall

        IconButton {
            id: button

            anchors.verticalCenter: parent.verticalCenter
            icon: root.icon
            onClicked: root.moved(root.reset)
        }

        Text {
            id: name

            anchors.verticalCenter: parent.verticalCenter
            width: 72
            text: root.label
            elide: Text.ElideRight
            color: Theme.foreground
            font.pixelSize: Theme.textBody
            font.family: Theme.fontFamily
        }

        Slider {
            id: slider

            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - button.width - name.width - number.width - Theme.spaceSmall * 3
            thickness: 6
            value: root.toValue(root.value)
            reset: root.toValue(root.reset)
            onMoved: fraction => root.moved(root.toNumber(fraction))
            // A double click resets with only a release.
            onReleased: fraction => root.moved(root.toNumber(fraction))
        }

        RollingText {
            id: number

            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(implicitWidth, widest.advanceWidth)
            text: `${root.toNumber(slider.shown)}${root.suffix}`
            color: Theme.muted
            pixelSize: Theme.textCaption
            weight: Theme.weightLabel

            TextMetrics {
                id: widest

                font: number.font
                // The widest value the range has, so the number never shifts
                // the slider.
                text: `${root.minimum < 0 ? "-" : ""}${Math.max(Math.abs(root.minimum), Math.abs(root.maximum))}${root.suffix}`
            }
        }
    }
}
