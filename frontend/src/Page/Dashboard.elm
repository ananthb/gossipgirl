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
            "Editorial Desk"
            "Overview of your content inputs, email outputs, issues, and automated digests."
            [ a [ Route.href Route.Issues, class "btn btn-primary" ] [ text "Compose Issue" ]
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
        [ statCard Route.Inputs "Inputs" s.inputs
        , statCard Route.Outputs "Outputs" s.outputs
        , statCard Route.People "Subscribers" s.subscribers
        , statCard Route.Issues "Issues" s.issues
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
            [ h2 [] [ text "Recent Issues" ]
            , a [ Route.href Route.Issues, class "small" ] [ text "View all" ]
            ]
        , case issuesData of
            RemoteData.Success issues ->
                if List.isEmpty issues then
                    Ui.emptyState "No issues drafted yet."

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
                Ui.emptyState "Loading recent issues…"

            RemoteData.NotAsked ->
                Ui.emptyState "Loading recent issues…"

            RemoteData.Failure _ ->
                Ui.emptyState "Could not load recent issues."
        ]


viewActiveDigests : WebData (List DigestRule) -> Html msg
viewActiveDigests digestsData =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ h2 [] [ text "Automated Digests" ]
            , a [ Route.href Route.Digests, class "small" ] [ text "Manage" ]
            ]
        , case digestsData of
            RemoteData.Success digests ->
                if List.isEmpty digests then
                    Ui.emptyState "No automated digests configured yet."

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
            [ text "Connect read-only Git/Hugo repositories as inputs, configure write-only email outputs, and invite editors with scoped read/draft/publish permissions." ]
        , div [ class "row-actions" ]
            [ a [ Route.href Route.Inputs, class "btn" ] [ text "Configure Inputs" ]
            , a [ Route.href Route.Outputs, class "btn" ] [ text "Email Outputs & Embed Code" ]
            , a [ Route.href Route.People, class "btn" ] [ text "Subscribers & Team" ]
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
