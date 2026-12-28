module Page.Content exposing (view, viewSubNav)

{-| Content hub: unified overview of Feeds, Campaigns, and Digests with sub-page navigation.
-}

import Html exposing (Html, a, div, h2, nav, p, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (class)
import RemoteData exposing (WebData)
import Route exposing (Route)
import Types exposing (Bootstrap, DigestRule, InputSource, Issue)
import Ui


viewSubNav : Route -> Html msg
viewSubNav current =
    nav [ class "tabs" ]
        [ subTab current Route.Content "Overview"
        , subTab current Route.Inputs "Feeds"
        , subTab current Route.Issues "Campaigns"
        , subTab current Route.Digests "Digests"
        ]


subTab : Route -> Route -> String -> Html msg
subTab current target labelText =
    a
        [ Route.href target
        , class
            (if current == target then
                "tab is-active"

             else
                "tab"
            )
        ]
        [ text labelText ]


view : Bootstrap -> WebData (List InputSource) -> WebData (List Issue) -> WebData (List DigestRule) -> Html msg
view _ inputsData issuesData digestsData =
    div [ class "page-wrap" ]
        [ viewSubNav Route.Content
        , Ui.pageHeader
            "Content"
            "All of your feeds, campaigns, and scheduled digests in one place."
            [ a [ Route.href Route.Issues, class "btn btn-primary" ] [ text "New Campaign" ]
            , a [ Route.href Route.Digests, class "btn" ] [ text "New Digest" ]
            , a [ Route.href Route.Inputs, class "btn" ] [ text "Add Feed" ]
            ]
        , viewFeedsSection inputsData
        , viewCampaignsSection issuesData
        , viewDigestsSection digestsData
        ]


viewFeedsSection : WebData (List InputSource) -> Html msg
viewFeedsSection inputsData =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ div []
                [ h2 [] [ text "Feeds" ]
                , p [ class "muted small" ] [ text "Content sources that supply posts and events for digests." ]
                ]
            , a [ Route.href Route.Inputs, class "btn btn-sm" ] [ text "Manage Feeds" ]
            ]
        , case inputsData of
            RemoteData.Success inputs ->
                if List.isEmpty inputs then
                    Ui.emptyState "No feeds configured yet."

                else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Feed" ]
                                    , th [] [ text "Source" ]
                                    , th [] [ text "Provider" ]
                                    ]
                                ]
                            , tbody []
                                (inputs
                                    |> List.take 6
                                    |> List.map
                                        (\inp ->
                                            tr []
                                                [ td [] [ text inp.name ]
                                                , td [ class "mono small muted" ]
                                                    [ text
                                                        (if String.isEmpty inp.repo then
                                                            inp.baseUrl

                                                         else
                                                            inp.repo
                                                        )
                                                    ]
                                                , td [] [ Ui.badge "" inp.provider ]
                                                ]
                                        )
                                )
                            ]
                        ]

            RemoteData.Loading ->
                Ui.emptyState "Loading feeds…"

            RemoteData.NotAsked ->
                Ui.emptyState "Loading feeds…"

            RemoteData.Failure _ ->
                Ui.emptyState "Could not load feeds."
        ]


viewCampaignsSection : WebData (List Issue) -> Html msg
viewCampaignsSection issuesData =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ div []
                [ h2 [] [ text "Campaigns" ]
                , p [ class "muted small" ] [ text "Newsletter issues drafted or sent to your subscriber lists." ]
                ]
            , a [ Route.href Route.Issues, class "btn btn-sm" ] [ text "Manage Campaigns" ]
            ]
        , case issuesData of
            RemoteData.Success issues ->
                if List.isEmpty issues then
                    Ui.emptyState "No campaigns yet."

                else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Subject" ]
                                    , th [] [ text "Status" ]
                                    , th [] [ text "Delivery" ]
                                    ]
                                ]
                            , tbody []
                                (issues
                                    |> List.take 6
                                    |> List.map
                                        (\issue ->
                                            tr []
                                                [ td [] [ text issue.subject ]
                                                , td [] [ issueStatusBadge issue.status ]
                                                , td [ class "mono small" ]
                                                    [ text (String.fromInt issue.sentCount ++ " / " ++ String.fromInt issue.totalRecipients) ]
                                                ]
                                        )
                                )
                            ]
                        ]

            RemoteData.Loading ->
                Ui.emptyState "Loading campaigns…"

            RemoteData.NotAsked ->
                Ui.emptyState "Loading campaigns…"

            RemoteData.Failure _ ->
                Ui.emptyState "Could not load campaigns."
        ]


viewDigestsSection : WebData (List DigestRule) -> Html msg
viewDigestsSection digestsData =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ div []
                [ h2 [] [ text "Digests" ]
                , p [ class "muted small" ] [ text "Scheduled rules that turn feed updates into campaigns automatically." ]
                ]
            , a [ Route.href Route.Digests, class "btn btn-sm" ] [ text "Manage Digests" ]
            ]
        , case digestsData of
            RemoteData.Success digests ->
                if List.isEmpty digests then
                    Ui.emptyState "No digests yet."

                else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Digest" ]
                                    , th [] [ text "Schedule" ]
                                    , th [] [ text "Mode" ]
                                    ]
                                ]
                            , tbody []
                                (digests
                                    |> List.take 6
                                    |> List.map
                                        (\d ->
                                            tr []
                                                [ td [] [ text d.name ]
                                                , td [ class "mono small" ] [ text d.cronSchedule ]
                                                , td [] [ Ui.permBadge d.approvalMode ]
                                                ]
                                        )
                                )
                            ]
                        ]

            RemoteData.Loading ->
                Ui.emptyState "Loading digests…"

            RemoteData.NotAsked ->
                Ui.emptyState "Loading digests…"

            RemoteData.Failure _ ->
                Ui.emptyState "Could not load digests."
        ]


issueStatusBadge : String -> Html msg
issueStatusBadge status =
    case status of
        "sent" ->
            Ui.badge "badge-ok" "sent"

        "sending" ->
            Ui.badge "badge-warn" "sending"

        "failed" ->
            Ui.badge "badge-bad" "failed"

        _ ->
            Ui.badge "badge-draft" status
