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
    | Subscribers
    | Issues
    | Digests
    | Team
    | Account
    | NotFound


parser : Parser (Route -> a) a
parser =
    oneOf
        [ Parser.map Dashboard top
        , Parser.map Inputs (s "inputs")
        , Parser.map Outputs (s "outputs")
        , Parser.map Subscribers (s "subscribers")
        , Parser.map Subscribers (s "people")
        , Parser.map Issues (s "issues")
        , Parser.map Digests (s "digests")
        , Parser.map Team (s "team")
        , Parser.map Account (s "account")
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

        Subscribers ->
            "/subscribers"

        Issues ->
            "/issues"

        Digests ->
            "/digests"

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

        Inputs ->
            "Feeds"

        Outputs ->
            "Subscriber Lists"

        Subscribers ->
            "Subscribers"

        Issues ->
            "Campaigns"

        Digests ->
            "Digests"

        Team ->
            "Team"

        Account ->
            "Account"

        NotFound ->
            "Not Found"
