module Route exposing (Route(..), fromUrl, href, isContentRoute, title, toPath)

{-| Client-side route definitions and URL parser.
-}

import Html
import Html.Attributes
import Url exposing (Url)
import Url.Parser as Parser exposing (Parser, oneOf, s, top)


type Route
    = Dashboard
    | Content
    | Inputs
    | Issues
    | Digests
    | Subscribers
    | Team
    | Account
    | NotFound


parser : Parser (Route -> a) a
parser =
    oneOf
        [ Parser.map Dashboard top
        , Parser.map Content (s "content")
        , Parser.map Inputs (s "inputs")
        , Parser.map Issues (s "issues")
        , Parser.map Digests (s "digests")
        , Parser.map Subscribers (s "subscribers")
        , Parser.map Subscribers (s "outputs")
        , Parser.map Subscribers (s "people")
        , Parser.map Team (s "team")
        , Parser.map Account (s "account")
        ]


fromUrl : Url -> Route
fromUrl url =
    Parser.parse parser url |> Maybe.withDefault NotFound


isContentRoute : Route -> Bool
isContentRoute route =
    case route of
        Content ->
            True

        Inputs ->
            True

        Issues ->
            True

        Digests ->
            True

        _ ->
            False


toPath : Route -> String
toPath route =
    case route of
        Dashboard ->
            "/"

        Content ->
            "/content"

        Inputs ->
            "/inputs"

        Issues ->
            "/issues"

        Digests ->
            "/digests"

        Subscribers ->
            "/subscribers"

        Team ->
            "/team"

        Account ->
            "/account"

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

        Content ->
            "Content"

        Inputs ->
            "Feeds"

        Issues ->
            "Campaigns"

        Digests ->
            "Digests"

        Subscribers ->
            "Subscribers"

        Team ->
            "Team"

        Account ->
            "Account"

        NotFound ->
            "Not Found"
