module Page.Digests exposing (Model, Msg, init, load, update, view)

{-| Automated digest rules: schedule, filters, optional AI drafting, and Preview.
-}

import Api
import Html exposing (Html, button, div, form, h2, h3, input, label, li, option, p, pre, select, span, table, tbody, td, text, textarea, th, thead, tr, ul)
import Html.Attributes exposing (checked, class, disabled, placeholder, required, selected, title, type_, value)
import Html.Events exposing (onCheck, onClick, onInput, onSubmit)
import Http
import Page.Content
import RemoteData exposing (WebData)
import Route
import Types exposing (Bootstrap, DigestDryRunResult, DigestLastRun, DigestRule, InputSource, OutputChannel)
import Ui


type alias Model =
    { digests : WebData (List DigestRule)
    , inputs : WebData (List InputSource)
    , outputs : WebData (List OutputChannel)
    , showForm : Bool
    , editingId : Maybe String
    , name : String
    , selectedInputIds : List String
    , selectedOutputIds : List String
    , filterMode : String
    , upcomingDays : String
    , cronSchedule : String
    , aiEnabled : Bool
    , aiPrompt : String
    , approvalMode : String
    , subjectTemplate : String
    , enabled : Bool
    , saving : Bool
    , runningId : Maybe String
    , dryRunResult : Maybe DigestDryRunResult
    , feedback : Maybe ( String, String )
    }


type Msg
    = GotDigests (Result Http.Error (List DigestRule))
    | GotInputs (Result Http.Error (List InputSource))
    | GotOutputs (Result Http.Error (List OutputChannel))
    | ToggleForm
    | OpenEditForm DigestRule
    | SetName String
    | ToggleInput String
    | ToggleOutput String
    | SetFilterMode String
    | SetUpcomingDays String
    | SetCronSchedule String
    | SetAiEnabled Bool
    | SetAiPrompt String
    | SetApprovalMode String
    | SetSubjectTemplate String
    | SetEnabled Bool
    | SubmitForm
    | SavedDigest Bool (Result Http.Error DigestRule)
    | DeleteDigest String
    | DeletedDigest String (Result Http.Error ())
    | RunDryRun String
    | GotDryRun (Result Http.Error DigestDryRunResult)
    | CloseDryRun
    | DismissFeedback


init : Model
init =
    { digests = RemoteData.NotAsked
    , inputs = RemoteData.NotAsked
    , outputs = RemoteData.NotAsked
    , showForm = False
    , editingId = Nothing
    , name = ""
    , selectedInputIds = []
    , selectedOutputIds = []
    , filterMode = "published_since_last_run"
    , upcomingDays = "7"
    , cronSchedule = "0 9 * * 1"
    , aiEnabled = False
    , aiPrompt = ""
    , approvalMode = "draft"
    , subjectTemplate = "{{name}} — {{date}}"
    , enabled = True
    , saving = False
    , runningId = Nothing
    , dryRunResult = Nothing
    , feedback = Nothing
    }


resetFormFields : Model -> Model
resetFormFields model =
    { model
        | editingId = Nothing
        , name = ""
        , selectedInputIds = []
        , selectedOutputIds = []
        , filterMode = "published_since_last_run"
        , upcomingDays = "7"
        , cronSchedule = "0 9 * * 1"
        , aiEnabled = False
        , aiPrompt = ""
        , approvalMode = "draft"
        , subjectTemplate = "{{name}} — {{date}}"
        , enabled = True
    }


load : String -> Model -> ( Model, Cmd Msg )
load orgId model =
    ( { model
        | digests = RemoteData.Loading
        , inputs = RemoteData.Loading
        , outputs = RemoteData.Loading
      }
    , Cmd.batch
        [ Api.getDigests orgId GotDigests
        , Api.getInputs orgId GotInputs
        , Api.getOutputs orgId GotOutputs
        ]
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        GotDigests res ->
            ( { model | digests = RemoteData.fromResult res }, Cmd.none )

        GotInputs res ->
            ( { model | inputs = RemoteData.fromResult res }, Cmd.none )

        GotOutputs res ->
            ( { model | outputs = RemoteData.fromResult res }, Cmd.none )

        ToggleForm ->
            if model.showForm then
                ( { model | showForm = False, editingId = Nothing, feedback = Nothing }, Cmd.none )

            else
                let
                    fresh =
                        resetFormFields model
                in
                ( { fresh | showForm = True, feedback = Nothing }, Cmd.none )

        OpenEditForm item ->
            ( { model
                | showForm = True
                , editingId = Just item.id
                , name = item.name
                , selectedInputIds = item.inputIds
                , selectedOutputIds = item.outputIds
                , filterMode = item.filterMode
                , upcomingDays = String.fromInt item.upcomingDays
                , cronSchedule = item.cronSchedule
                , aiEnabled = item.aiEnabled
                , aiPrompt = item.aiPrompt
                , approvalMode = item.approvalMode
                , subjectTemplate =
                    if String.isEmpty (String.trim item.subjectTemplate) then
                        "{{name}} — {{date}}"

                    else
                        item.subjectTemplate
                , enabled = item.enabled
                , feedback = Nothing
              }
            , Cmd.none
            )

        SetName v ->
            ( { model | name = v }, Cmd.none )

        ToggleInput id ->
            ( { model | selectedInputIds = Ui.toggleMember id model.selectedInputIds }, Cmd.none )

        ToggleOutput id ->
            ( { model | selectedOutputIds = Ui.toggleMember id model.selectedOutputIds }, Cmd.none )

        SetFilterMode v ->
            ( { model | filterMode = v }, Cmd.none )

        SetUpcomingDays v ->
            ( { model | upcomingDays = v }, Cmd.none )

        SetCronSchedule v ->
            ( { model | cronSchedule = v }, Cmd.none )

        SetAiEnabled v ->
            ( { model | aiEnabled = v }, Cmd.none )

        SetAiPrompt v ->
            ( { model | aiPrompt = v }, Cmd.none )

        SetApprovalMode v ->
            ( { model | approvalMode = v }, Cmd.none )

        SetSubjectTemplate v ->
            ( { model | subjectTemplate = v }, Cmd.none )

        SetEnabled v ->
            ( { model | enabled = v }, Cmd.none )

        SubmitForm ->
            let
                days =
                    String.toInt model.upcomingDays |> Maybe.withDefault 7

                subjectTpl =
                    let
                        trimmed =
                            String.trim model.subjectTemplate
                    in
                    if String.isEmpty trimmed then
                        "{{name}} — {{date}}"

                    else
                        trimmed

                payload =
                    { name = String.trim model.name
                    , inputIds = model.selectedInputIds
                    , outputIds = model.selectedOutputIds
                    , filterMode = model.filterMode
                    , upcomingDays = days
                    , cronSchedule = String.trim model.cronSchedule
                    , aiEnabled = model.aiEnabled
                    , aiPrompt = String.trim model.aiPrompt
                    , approvalMode = model.approvalMode
                    , subjectTemplate = subjectTpl
                    , enabled = model.enabled
                    }
            in
            ( { model | saving = True, feedback = Nothing }
            , case model.editingId of
                Just id ->
                    Api.updateDigest id payload (SavedDigest True)

                Nothing ->
                    Api.createDigest payload (SavedDigest False)
            )

        SavedDigest isEdit (Ok saved) ->
            let
                upsert xs =
                    if isEdit && List.any (\d -> d.id == saved.id) xs then
                        List.map
                            (\d ->
                                if d.id == saved.id then
                                    saved

                                else
                                    d
                            )
                            xs

                    else
                        saved :: xs

                fresh =
                    resetFormFields model

                verb =
                    if isEdit then
                        "updated"

                    else
                        "created"
            in
            ( { fresh
                | digests = RemoteData.map upsert model.digests
                , saving = False
                , showForm = False
                , feedback = Just ( "alert-ok", "Digest \"" ++ saved.name ++ "\" " ++ verb ++ "." )
              }
            , Cmd.none
            )

        SavedDigest _ (Err err) ->
            ( { model | saving = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        DeleteDigest id ->
            ( { model | feedback = Nothing }
            , Api.deleteDigest id (DeletedDigest id)
            )

        DeletedDigest id (Ok ()) ->
            ( { model
                | digests = RemoteData.map (List.filter (\d -> d.id /= id)) model.digests
                , showForm =
                    if model.editingId == Just id then
                        False

                    else
                        model.showForm
                , editingId =
                    if model.editingId == Just id then
                        Nothing

                    else
                        model.editingId
                , dryRunResult =
                    case model.dryRunResult of
                        Just r ->
                            if r.digestId == id then
                                Nothing

                            else
                                Just r

                        Nothing ->
                            Nothing
                , feedback = Just ( "alert-ok", "Digest deleted." )
              }
            , Cmd.none
            )

        DeletedDigest _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        RunDryRun id ->
            ( { model | runningId = Just id, feedback = Nothing }
            , Api.dryRunDigest id GotDryRun
            )

        GotDryRun (Ok res) ->
            let
                count =
                    if res.itemCount > 0 then
                        res.itemCount

                    else
                        List.length res.items

                msgText =
                    if res.skippedEmpty then
                        "Preview complete: no matching items (this run would be skipped)."

                    else
                        "Found " ++ String.fromInt count ++ " item(s)."
            in
            ( { model
                | runningId = Nothing
                , dryRunResult = Just res
                , feedback = Just ( "alert-ok", msgText )
              }
            , Cmd.none
            )

        GotDryRun (Err err) ->
            ( { model | runningId = Nothing, feedback = Just ( "alert-bad", "Preview failed: " ++ Api.httpErrorToString err ) }, Cmd.none )

        CloseDryRun ->
            ( { model | dryRunResult = Nothing }, Cmd.none )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


view : Bootstrap -> Model -> Html Msg
view bootstrap model =
    div [ class "page-wrap" ]
        [ Page.Content.viewSubNav Route.Digests
        , Ui.pageHeader
            "Digests"
            "A digest checks your feeds on a schedule. It turns matching posts or events into a campaign for review or sends it automatically."
            [ button [ type_ "button", class "btn btn-primary", onClick ToggleForm ]
                [ text
                    (if model.showForm then
                        "Cancel"

                     else
                        "New Digest"
                    )
                ]
            ]
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if model.showForm then
            viewForm bootstrap model

          else
            text ""
        , viewDigestsTable model
        , case model.dryRunResult of
            Just res ->
                viewDryRunPreview res

            Nothing ->
                text ""
        ]


viewForm : Bootstrap -> Model -> Html Msg
viewForm bootstrap model =
    let
        isEditing =
            model.editingId /= Nothing

        inputs =
            RemoteData.withDefault [] model.inputs

        outputs =
            RemoteData.withDefault [] model.outputs
                |> List.filter (\out -> Types.canDraftOutput bootstrap.user bootstrap.permissions out.id)
    in
    div [ class "card" ]
        [ h2 []
            [ text
                (if isEditing then
                    "Edit Digest"

                 else
                    "New Digest"
                )
            ]
        , form [ onSubmit SubmitForm ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "Digest Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Monday Roundup", value model.name, onInput SetName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Schedule (UTC, hourly cron)" ]
                    , input [ class "input mono", type_ "text", required True, placeholder "0 9 * * 1", value model.cronSchedule, onInput SetCronSchedule ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Subject Template" ]
                    , input [ class "input", type_ "text", placeholder "{{name}} — {{date}}", value model.subjectTemplate, onInput SetSubjectTemplate ] []
                    , p [ class "muted small" ] [ text "Supports {{name}}, {{date}}, and {{count}}." ]
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Filter Mode" ]
                    , select [ class "select", onInput SetFilterMode ]
                        [ option [ value "published_since_last_run", selected (model.filterMode == "published_since_last_run") ] [ text "Published since last run" ]
                        , option [ value "upcoming_days", selected (model.filterMode == "upcoming_days") ] [ text "Upcoming events (next N days)" ]
                        ]
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Approval Mode" ]
                    , select [ class "select", onInput SetApprovalMode ]
                        [ option [ value "draft", selected (model.approvalMode == "draft") ] [ text "Save as a draft" ]
                        , option [ value "auto_send", selected (model.approvalMode == "auto_send") ] [ text "Send automatically" ]
                        ]
                    ]
                , if model.filterMode == "upcoming_days" then
                    div [ class "field" ]
                        [ label [] [ text "Upcoming Window (days)" ]
                        , input [ class "input", type_ "number", value model.upcomingDays, onInput SetUpcomingDays ] []
                        ]

                  else
                    text ""
                , div [ class "field field-full" ]
                    [ label [] [ text "Feeds" ]
                    , if List.isEmpty inputs then
                        p [ class "muted small" ] [ text "Add a feed first." ]

                      else
                        div [ class "check-group" ]
                            (List.map
                                (\inp ->
                                    label [ class "check-label" ]
                                        [ input
                                            [ type_ "checkbox"
                                            , checked (List.member inp.id model.selectedInputIds)
                                            , onCheck (\_ -> ToggleInput inp.id)
                                            ]
                                            []
                                        , span []
                                            [ text
                                                (if String.isEmpty inp.name then
                                                    inp.repo

                                                 else
                                                    inp.name
                                                )
                                            ]
                                        ]
                                )
                                inputs
                            )
                    ]
                , div [ class "field field-full" ]
                    [ label [] [ text "Subscriber Lists" ]
                    , if List.isEmpty outputs then
                        p [ class "muted small" ] [ text "Create a subscriber list first." ]

                      else
                        div [ class "check-group" ]
                            (List.map
                                (\out ->
                                    label [ class "check-label" ]
                                        [ input
                                            [ type_ "checkbox"
                                            , checked (List.member out.id model.selectedOutputIds)
                                            , disabled (model.approvalMode == "auto_send" && not (List.member out.id model.selectedOutputIds) && not (Types.canPublishOutput bootstrap.user bootstrap.permissions out.id))
                                            , onCheck (\_ -> ToggleOutput out.id)
                                            ]
                                            []
                                        , span [] [ text out.name ]
                                        ]
                                )
                                outputs
                            )
                    ]
                , div [ class "field field-full" ]
                    [ label [ class "check-label" ]
                        [ input [ type_ "checkbox", checked model.enabled, onCheck SetEnabled ] []
                        , span [] [ text "Enabled (run automatically on schedule)" ]
                        ]
                    ]
                , div [ class "field field-full" ]
                    [ label [ class "check-label" ]
                        [ input [ type_ "checkbox", checked model.aiEnabled, onCheck SetAiEnabled ] []
                        , span [] [ text "Use AI to draft the campaign" ]
                        ]
                    ]
                , if model.aiEnabled then
                    div [ class "field field-full" ]
                        [ label [] [ text "Custom AI Prompt (optional)" ]
                        , textarea
                            [ class "textarea"
                            , placeholder "Summarize each post in one sentence."
                            , value model.aiPrompt
                            , onInput SetAiPrompt
                            ]
                            []
                        ]

                  else
                    text ""
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick ToggleForm ] [ text "Cancel" ]
                , button
                    [ type_ "submit"
                    , class "btn btn-primary"
                    , disabled
                        (model.saving
                            || List.isEmpty model.selectedInputIds
                            || List.isEmpty model.selectedOutputIds
                            || (model.approvalMode == "auto_send" && not (Types.canPublishAllOutputs bootstrap.user bootstrap.permissions model.selectedOutputIds))
                        )
                    ]
                    [ text
                        (if model.saving then
                            "Saving…"

                         else if isEditing then
                            "Save Digest"

                         else
                            "Create Digest"
                        )
                    ]
                ]
            ]
        ]


viewDigestsTable : Model -> Html Msg
viewDigestsTable model =
    case model.digests of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading digests…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading digests…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success digests ->
            div [ class "card" ]
                [ if List.isEmpty digests then
                    Ui.emptyState "Create a digest to send updates from your feeds on a schedule."

                  else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Digest" ]
                                    , th [] [ text "Filter" ]
                                    , th [] [ text "Schedule" ]
                                    , th [] [ text "Drafting" ]
                                    , th [] [ text "Last Run" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody [] (List.map (viewDigestRow model.runningId) digests)
                            ]
                        ]
                ]


viewLastRun : Maybe DigestLastRun -> Html Msg
viewLastRun maybeRun =
    case maybeRun of
        Nothing ->
            span [ class "muted small" ] [ text "Never" ]

        Just lr ->
            let
                badgeClass =
                    case lr.status of
                        "failed" ->
                            "badge-bad"

                        "skipped_empty" ->
                            ""

                        _ ->
                            "badge-ok"

                tooltipAttrs =
                    case lr.error of
                        Just errMsg ->
                            [ title errMsg ]

                        Nothing ->
                            if String.isEmpty lr.startedAt then
                                []

                            else
                                [ title lr.startedAt ]
            in
            div tooltipAttrs
                [ div [ class "row-actions" ]
                    [ Ui.badge badgeClass lr.status
                    , span [ class "muted small" ] [ text (String.fromInt lr.itemsFound ++ " items") ]
                    ]
                , case lr.error of
                    Just errMsg ->
                        if lr.status == "failed" && not (String.isEmpty (String.trim errMsg)) then
                            p [ class "small", Html.Attributes.style "color" "var(--bad, #b91c1c)", Html.Attributes.style "margin-top" "4px" ]
                                [ text errMsg ]

                        else
                            text ""

                    Nothing ->
                        text ""
                ]


viewDigestRow : Maybe String -> DigestRule -> Html Msg
viewDigestRow runningId item =
    let
        isRunning =
            runningId == Just item.id
    in
    tr []
        [ td []
            [ div [] [ text item.name ]
            , div [ class "row-actions" ]
                [ if item.enabled then
                    Ui.badge "badge-ok" "Enabled"

                  else
                    Ui.badge "badge-warn" "Paused"
                ]
            ]
        , td [ class "small" ]
            [ text
                (if item.filterMode == "upcoming_days" then
                    "Next " ++ String.fromInt item.upcomingDays ++ " days"

                 else
                    "New posts"
                )
            ]
        , td [ class "mono small" ] [ text item.cronSchedule ]
        , td []
            [ div [ class "row-actions" ]
                [ Ui.badge
                    (if item.approvalMode == "auto_send" then
                        "badge-publish"

                     else
                        "badge-draft"
                    )
                    (if item.approvalMode == "auto_send" then
                        "Send automatically"

                     else
                        "Save draft"
                    )
                , if item.aiEnabled then
                    Ui.badge "badge-read" "AI"

                  else
                    text ""
                ]
            ]
        , td [] [ viewLastRun item.lastRun ]
        , td []
            [ div [ class "row-actions" ]
                [ button [ type_ "button", class "btn btn-sm", onClick (OpenEditForm item) ] [ text "Edit" ]
                , button [ type_ "button", class "btn btn-sm", disabled isRunning, onClick (RunDryRun item.id) ]
                    [ text
                        (if isRunning then
                            "Running…"

                         else
                            "Preview"
                        )
                    ]
                , button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteDigest item.id) ] [ text "Delete" ]
                ]
            ]
        ]


viewDryRunPreview : DigestDryRunResult -> Html Msg
viewDryRunPreview res =
    let
        count =
            if res.itemCount > 0 then
                res.itemCount

            else
                List.length res.items
    in
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ h2 [] [ text "Preview" ]
            , div [ class "row-actions" ]
                [ span
                    [ class
                        (if res.skippedEmpty then
                            "badge"

                         else
                            "badge badge-ok"
                        )
                    ]
                    [ text (String.fromInt count ++ " items found") ]
                , if res.usedAi then
                    Ui.badge "badge-read" "AI"

                  else
                    Ui.badge "" "Deterministic"
                , button [ type_ "button", class "btn btn-sm", onClick CloseDryRun ] [ text "Close" ]
                ]
            ]
        , if res.skippedEmpty then
            Ui.emptyState "No matching items in this window — this digest run would be skipped without creating a campaign."

          else
            div []
                [ div [ class "preview-panel" ]
                    [ h3 [] [ text "Matched Items" ]
                    , if List.isEmpty res.items then
                        p [ class "muted small" ] [ text "No matching items for this window." ]

                      else
                        ul []
                            (List.map
                                (\it ->
                                    li []
                                        [ text
                                            (it.title
                                                ++ (if String.isEmpty it.date then
                                                        ""

                                                    else
                                                        " (" ++ it.date ++ ")"
                                                   )
                                            )
                                        ]
                                )
                                res.items
                            )
                    ]
                , div [ class "preview-panel" ]
                    [ h3 [] [ text ("Drafted Subject: " ++ res.draftedSubject) ]
                    , pre [ class "code-box" ] [ text res.draftedBody ]
                    ]
                ]
        ]
