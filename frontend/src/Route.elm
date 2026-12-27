module Route exposing (Route(..), fromUrl, href, title, toPath)

{-| Client-side route definitions and URL parser.
-}

import Html
import Html.Attributes
import Url exposing (Url)
import Url.Parser as Parser exposing (Parser, oneOf, s, top)


type Route
    = Dashboard
    | Inputs
    | Outputs
    | Issues
    | Digests
    | People
    | NotFound


parser : Parser (Route -> a) a
parser =
    oneOf
        [ Parser.map Dashboard top
        , Parser.map Inputs (s "inputs")
        , Parser.map Outputs (s "outputs")
        , Parser.map Issues (s "issues")
        , Parser.map Digests (s "digests")
        , Parser.map People (s "people")
        ]


fromUrl : Url -> Route
fromUrl url =
    Parser.parse parser url |> Maybe.withDefault NotFound


toPath : Route -> String
toPath route =
    case route of
        Dashboard ->
            "/"

        Inputs ->
            "/inputs"

        Outputs ->
            "/outputs"

        Issues ->
            "/issues"

        Digests ->
            "/digests"

        People ->
            "/people"

        NotFound ->
            "/"


href : Route -> Html.Attribute msg
href route =
    Html.Attributes.href (toPath route)


title : Route -> String
title route =
    case route of
        Dashboard ->
            "Dashboard"

        Inputs ->
            "Feeds"

        Outputs ->
            "Subscriber Lists"

        Issues ->
            "Campaigns"

        Digests ->
            "Digests"

        People ->
            "People"

        NotFound ->
            "Not Found"
