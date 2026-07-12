#!/bin/sh

tag_count="${RS_YAMBAR_TAG_COUNT:-9}"
output="${YAMBAR_MANGO_OUTPUT:-DP-1}"

emit_states() {
  /home/trqwenyy/.config/yambar/scripts/workspaces.sh | awk -F'|' -v tag_count="$tag_count" '
    function roman(idx) {
      return substr("I II III IV V VI VII VIII IX", starts[idx], lens[idx])
    }

    BEGIN {
      split("1 3 6 10 13 15 18 22 27", starts)
      split("1 2 3 2 1 2 3 4 2", lens)
    }

    /^state[0-9]+\|string\|/ {
      state = $1
      sub(/^state/, "", state)
      states[state] = $3
    }

    NF == 0 {
      text = ""
      for (i = 1; i <= tag_count; i++) {
        if (states[i] == "active") {
          text = text (text == "" ? "" : " ") "[" roman(i) "]"
        } else if (states[i] == "occupied") {
          text = text (text == "" ? "" : " ") roman(i)
        }
      }
      print "text|string|" text
      print ""
      fflush()
      delete states
    }
  '
}

YAMBAR_MANGO_OUTPUT="$output" emit_states
