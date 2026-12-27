module Page.Dashboard exposing (view)

{-| Editorial overview page: stats, quick actions, and recent activity.
-}

import Html exposing (Html, a, div, h2, p, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (class)
import RemoteData exposing (WebData)
import Route
import Types exposing (Bootstrap, DigestRule, Issue)
import Ui


view : Bootstrap -> WebData (List Issue) -> WebData (List DigestRule) -> Html msg
view bootstrap issuesData digestsData =
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "Dashboard"
            "A campaign is one newsletter email. A digest checks your feeds on a schedule and creates a campaign when it finds matching content."
            [ a [ Route.href Route.Issues, class "btn btn-primary" ] [ text "New Campaign" ]
            , a [ Route.href Route.Digests, class "btn" ] [ text "New Digest" ]
            ]
        , viewStats bootstrap
        , div [ class "grid-2" ]
            [ viewRecentIssues issuesData
            , viewActiveDigests digestsData
            ]
        , viewQuickLinks
        ]


viewStats : Bootstrap -> Html msg
viewStats bootstrap =
    let
        s =
            bootstrap.stats
    in
    div [ class "stat-grid" ]
        [ statCard Route.Inputs "Feeds" s.inputs
        , statCard Route.Outputs "Subscriber Lists" s.outputs
        , statCard Route.Subscribers "Subscribers" s.subscribers
        , statCard Route.Issues "Campaigns" s.issues
        , statCard Route.Digests "Digests" s.digests
        ]


statCard : Route.Route -> String -> Int -> Html msg
statCard route label count =
    a [ Route.href route, class "stat-card" ]
        [ span [ class "stat-label" ] [ text label ]
        , span [ class "stat-value" ] [ text (String.fromInt count) ]
        ]


viewRecentIssues : WebData (List Issue) -> Html msg
viewRecentIssues issuesData =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ h2 [] [ text "Recent Campaigns" ]
            , a [ Route.href Route.Issues, class "small" ] [ text "View all" ]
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
                                    |> List.take 5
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
                Ui.emptyState "Loading recent campaigns…"

            RemoteData.NotAsked ->
                Ui.emptyState "Loading recent campaigns…"

            RemoteData.Failure _ ->
                Ui.emptyState "Could not load recent campaigns."
        ]


viewActiveDigests : WebData (List DigestRule) -> Html msg
viewActiveDigests digestsData =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ h2 [] [ text "Digests" ]
            , a [ Route.href Route.Digests, class "small" ] [ text "Manage" ]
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
                                    |> List.take 5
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


viewQuickLinks : Html msg
viewQuickLinks =
    div [ class "card" ]
        [ h2 [] [ text "Quick Links" ]
        , p [ class "muted small" ]
            [ text "Choose feeds for your content and subscriber lists for the people you reach." ]
        , div [ class "row-actions" ]
            [ a [ Route.href Route.Inputs, class "btn" ] [ text "Manage Feeds" ]
            , a [ Route.href Route.Outputs, class "btn" ] [ text "Subscriber Lists & Channels" ]
            , a [ Route.href Route.Subscribers, class "btn" ] [ text "Subscribers" ]
            , a [ Route.href Route.Team, class "btn" ] [ text "Team" ]
            ]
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
