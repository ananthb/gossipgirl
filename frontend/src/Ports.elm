port module Ports exposing
    ( Theme(..)
    , copyText
    , nextTheme
    , setTheme
    , themeFromString
    , themeLabel
    , themeToString
    )

{-| JavaScript port bridge for theme persistence and clipboard copy.
-}

import Json.Encode as E


type Theme
    = System
    | Light
    | Dark


themeFromString : String -> Theme
themeFromString raw =
    case raw of
        "light" ->
            Light

        "dark" ->
            Dark

        _ ->
            System


themeToString : Theme -> String
themeToString theme =
    case theme of
        System ->
            "system"

        Light ->
            "light"

        Dark ->
            "dark"


themeLabel : Theme -> String
themeLabel theme =
    case theme of
        System ->
            "Theme: Auto"

        Light ->
            "Theme: Paper"

        Dark ->
            "Theme: Ink"


nextTheme : Theme -> Theme
nextTheme theme =
    case theme of
        System ->
            Light

        Light ->
            Dark

        Dark ->
            System


setTheme : Theme -> Cmd msg
setTheme theme =
    applyTheme (E.string (themeToString theme))


port applyTheme : E.Value -> Cmd msg


port copyText : String -> Cmd msg
