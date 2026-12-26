module Ui exposing
    ( alertBanner
    , badge
    , emptyState
    , errorCard
    , loadingCard
    , pageHeader
    , permBadge
    , toggleMember
    )

{-| Shared UI building blocks for GossipGirl pages.
-}

import Html exposing (Html, button, div, h1, p, span, text)
import Html.Attributes exposing (class, type_)
import Html.Events exposing (onClick)


pageHeader : String -> String -> List (Html msg) -> Html msg
pageHeader titleText subtitleText actions =
    div [ class "page-header" ]
        [ div [ class "page-header-copy" ]
            [ h1 [] [ text titleText ]
            , p [ class "page-subtitle" ] [ text subtitleText ]
            ]
        , if List.isEmpty actions then
            text ""

          else
            div [ class "page-actions" ] actions
        ]


badge : String -> String -> Html msg
badge variant label =
    span [ class ("badge " ++ variant) ] [ text label ]


permBadge : String -> Html msg
permBadge role =
    case role of
        "read" ->
            badge "badge-read" "read"

        "draft" ->
            badge "badge-draft" "draft"

        "publish" ->
            badge "badge-publish" "publish"

        "admin" ->
            badge "badge-admin" "admin"

        _ ->
            badge "" role


alertBanner : String -> String -> Maybe msg -> Html msg
alertBanner variant message maybeDismiss =
    div [ class ("alert " ++ variant) ]
        [ span [] [ text message ]
        , case maybeDismiss of
            Just dismissMsg ->
                button [ type_ "button", class "btn btn-sm", onClick dismissMsg ] [ text "Dismiss" ]

            Nothing ->
                text ""
        ]


emptyState : String -> Html msg
emptyState message =
    div [ class "empty-state" ] [ text message ]


loadingCard : String -> Html msg
loadingCard label =
    div [ class "card" ]
        [ div [ class "empty-state" ] [ text label ] ]


errorCard : String -> Html msg
errorCard message =
    div [ class "alert alert-bad" ] [ text message ]


toggleMember : a -> List a -> List a
toggleMember item list =
    if List.member item list then
        List.filter (\x -> x /= item) list

    else
        list ++ [ item ]
