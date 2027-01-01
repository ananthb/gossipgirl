module Page.Issues exposing (Model, Msg, init, load, update, view)

{-| Markdown newsletter issues: compose, edit, test-send, and publish.
-}

import Api
import File exposing (File)
import File.Select
import Html exposing (Html, button, div, form, h2, input, label, p, span, table, tbody, td, text, textarea, th, thead, tr)
import Html.Attributes exposing (checked, class, disabled, placeholder, required, title, type_, value)
import Html.Events exposing (onCheck, onClick, onInput, onSubmit)
import Http
import Page.Content
import RemoteData exposing (WebData)
import Route
import Types exposing (Bootstrap, Issue, IssueVariant, OutputChannel, UploadedMedia)
import Ui


type alias Model =
    { issues : WebData (List Issue)
    , outputs : WebData (List OutputChannel)
    , editingId : Maybe String
    , showForm : Bool
    , subject : String
    , bodyMarkdown : String
    , selectedOutputIds : List String
    , waBodyText : String
    , waTemplateName : String
    , waTemplateLang : String
    , igCaption : String
    , igMediaUrls : String
    , testEmail : String
    , saving : Bool
    , uploadingImage : Bool
    , busyIssueId : Maybe String
    , feedback : Maybe ( String, String )
    }


type Msg
    = GotIssues (Result Http.Error (List Issue))
    | GotOutputs (Result Http.Error (List OutputChannel))
    | OpenNewForm
    | OpenEditForm Issue
    | CloseForm
    | SetSubject String
    | SetBodyMarkdown String
    | ToggleOutput String
    | SetWaBodyText String
    | SetWaTemplateName String
    | SetWaTemplateLang String
    | SetIgCaption String
    | SetIgMediaUrls String
    | SetTestEmail String
    | PickImage String
    | ImageSelected String File
    | UploadedImage String (Result Http.Error UploadedMedia)
    | SubmitForm
    | SavedIssue (Result Http.Error Issue)
    | DeleteIssue String
    | DeletedIssue String (Result Http.Error ())
    | TestSendIssue String
    | TestSentIssue (Result Http.Error ())
    | PublishIssue String
    | PublishedIssue (Result Http.Error Issue)
    | DismissFeedback


init : Model
init =
    { issues = RemoteData.NotAsked
    , outputs = RemoteData.NotAsked
    , editingId = Nothing
    , showForm = False
    , subject = ""
    , bodyMarkdown = ""
    , selectedOutputIds = []
    , waBodyText = ""
    , waTemplateName = ""
    , waTemplateLang = "en"
    , igCaption = ""
    , igMediaUrls = ""
    , testEmail = ""
    , saving = False
    , uploadingImage = False
    , busyIssueId = Nothing
    , feedback = Nothing
    }


load : String -> Model -> ( Model, Cmd Msg )
load orgId model =
    ( { model | issues = RemoteData.Loading, outputs = RemoteData.Loading }
    , Cmd.batch
        [ Api.getIssues orgId GotIssues
        , Api.getOutputs orgId GotOutputs
        ]
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        GotIssues result ->
            ( { model | issues = RemoteData.fromResult result }, Cmd.none )

        GotOutputs result ->
            ( { model | outputs = RemoteData.fromResult result }, Cmd.none )

        OpenNewForm ->
            ( { model
                | showForm = True
                , editingId = Nothing
                , subject = ""
                , bodyMarkdown = ""
                , selectedOutputIds = []
                , waBodyText = ""
                , waTemplateName = ""
                , waTemplateLang = "en"
                , igCaption = ""
                , igMediaUrls = ""
                , feedback = Nothing
              }
            , Cmd.none
            )

        OpenEditForm issue ->
            let
                findVariant ch =
                    List.filter (\v -> v.channel == ch) issue.variants |> List.head

                waVar =
                    findVariant "whatsapp"

                igVar =
                    findVariant "instagram"
            in
            ( { model
                | showForm = True
                , editingId = Just issue.id
                , subject = issue.subject
                , bodyMarkdown = issue.bodyMarkdown
                , selectedOutputIds = issue.outputIds
                , waBodyText = waVar |> Maybe.map .bodyText |> Maybe.withDefault ""
                , waTemplateName = waVar |> Maybe.map .templateName |> Maybe.withDefault ""
                , waTemplateLang =
                    waVar
                        |> Maybe.map .templateLang
                        |> Maybe.andThen
                            (\s ->
                                if String.isEmpty s then
                                    Nothing

                                else
                                    Just s
                            )
                        |> Maybe.withDefault "en"
                , igCaption = igVar |> Maybe.map .bodyText |> Maybe.withDefault ""
                , igMediaUrls = igVar |> Maybe.map (.mediaUrls >> String.join "\n") |> Maybe.withDefault ""
                , feedback = Nothing
              }
            , Cmd.none
            )

        CloseForm ->
            ( { model | showForm = False, editingId = Nothing }, Cmd.none )

        SetSubject v ->
            ( { model | subject = v }, Cmd.none )

        SetBodyMarkdown v ->
            ( { model | bodyMarkdown = v }, Cmd.none )

        ToggleOutput id ->
            ( { model | selectedOutputIds = Ui.toggleMember id model.selectedOutputIds }, Cmd.none )

        SetWaBodyText v ->
            ( { model | waBodyText = v }, Cmd.none )

        SetWaTemplateName v ->
            ( { model | waTemplateName = v }, Cmd.none )

        SetWaTemplateLang v ->
            ( { model | waTemplateLang = v }, Cmd.none )

        SetIgCaption v ->
            ( { model | igCaption = v }, Cmd.none )

        SetIgMediaUrls v ->
            ( { model | igMediaUrls = v }, Cmd.none )

        SetTestEmail v ->
            ( { model | testEmail = v }, Cmd.none )

        PickImage origin ->
            ( model
            , File.Select.file [ "image/png", "image/jpeg", "image/webp", "image/gif" ] (ImageSelected origin)
            )

        ImageSelected origin file ->
            ( { model | uploadingImage = True, feedback = Nothing }
            , Api.uploadMedia file (UploadedImage origin)
            )

        UploadedImage origin (Ok media) ->
            let
                trimmedOrigin =
                    String.trim origin

                baseOrigin =
                    if String.endsWith "/" trimmedOrigin then
                        String.dropRight 1 trimmedOrigin

                    else
                        trimmedOrigin

                imgUrl =
                    if String.isEmpty baseOrigin then
                        "/media/" ++ media.key

                    else
                        baseOrigin ++ "/media/" ++ media.key

                snippet =
                    "\n\n![image](" ++ imgUrl ++ ")"
            in
            ( { model
                | uploadingImage = False
                , bodyMarkdown = model.bodyMarkdown ++ snippet
                , feedback = Just ( "alert-ok", "Image uploaded and inserted into campaign body." )
              }
            , Cmd.none
            )

        UploadedImage _ (Err err) ->
            ( { model
                | uploadingImage = False
                , feedback = Just ( "alert-bad", "Image upload failed: " ++ Api.httpErrorToString err )
              }
            , Cmd.none
            )

        SubmitForm ->
            let
                igUrls =
                    model.igMediaUrls
                        |> String.lines
                        |> List.concatMap (String.split ",")
                        |> List.map String.trim
                        |> List.filter (not << String.isEmpty)

                waVariants =
                    if String.isEmpty (String.trim model.waBodyText) && String.isEmpty (String.trim model.waTemplateName) then
                        []

                    else
                        [ { channel = "whatsapp"
                          , subject = ""
                          , bodyMarkdown = ""
                          , bodyText = String.trim model.waBodyText
                          , templateName = String.trim model.waTemplateName
                          , templateLang = String.trim model.waTemplateLang
                          , templateParams = []
                          , buttonUrlParam = ""
                          , mediaUrls = []
                          }
                        ]

                igVariants =
                    if String.isEmpty (String.trim model.igCaption) && List.isEmpty igUrls then
                        []

                    else
                        [ { channel = "instagram"
                          , subject = ""
                          , bodyMarkdown = ""
                          , bodyText = String.trim model.igCaption
                          , templateName = ""
                          , templateLang = ""
                          , templateParams = []
                          , buttonUrlParam = ""
                          , mediaUrls = igUrls
                          }
                        ]

                payload =
                    { subject = String.trim model.subject
                    , bodyMarkdown = model.bodyMarkdown
                    , outputIds = model.selectedOutputIds
                    , variants = waVariants ++ igVariants
                    }
            in
            ( { model | saving = True, feedback = Nothing }
            , case model.editingId of
                Just id ->
                    Api.updateIssue id payload SavedIssue

                Nothing ->
                    Api.createIssue payload SavedIssue
            )

        SavedIssue (Ok saved) ->
            let
                upsert list =
                    if List.any (\i -> i.id == saved.id) list then
                        List.map
                            (\i ->
                                if i.id == saved.id then
                                    saved

                                else
                                    i
                            )
                            list

                    else
                        saved :: list
            in
            ( { model
                | issues = RemoteData.map upsert model.issues
                , saving = False
                , showForm = False
                , editingId = Nothing
                , subject = ""
                , bodyMarkdown = ""
                , selectedOutputIds = []
                , waBodyText = ""
                , waTemplateName = ""
                , waTemplateLang = "en"
                , igCaption = ""
                , igMediaUrls = ""
                , feedback = Just ( "alert-ok", "Saved campaign \"" ++ saved.subject ++ "\"." )
              }
            , Cmd.none
            )

        SavedIssue (Err err) ->
            ( { model
                | saving = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteIssue id ->
            ( { model | busyIssueId = Just id, feedback = Nothing }
            , Api.deleteIssue id (DeletedIssue id)
            )

        DeletedIssue id (Ok ()) ->
            ( { model
                | busyIssueId = Nothing
                , issues = RemoteData.map (List.filter (\i -> i.id /= id)) model.issues
                , feedback = Just ( "alert-ok", "Campaign deleted." )
              }
            , Cmd.none
            )

        DeletedIssue _ (Err err) ->
            ( { model | busyIssueId = Nothing, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        TestSendIssue id ->
            ( { model | busyIssueId = Just id, feedback = Nothing }
            , Api.testSendIssue id model.testEmail TestSentIssue
            )

        TestSentIssue (Ok ()) ->
            ( { model
                | busyIssueId = Nothing
                , feedback = Just ( "alert-ok", "Test email dispatched." )
              }
            , Cmd.none
            )

        TestSentIssue (Err err) ->
            ( { model
                | busyIssueId = Nothing
                , feedback = Just ( "alert-bad", "Test send failed: " ++ Api.httpErrorToString err )
              }
            , Cmd.none
            )

        PublishIssue id ->
            ( { model | busyIssueId = Just id, feedback = Nothing }
            , Api.publishIssue id PublishedIssue
            )

        PublishedIssue (Ok updated) ->
            ( { model
                | busyIssueId = Nothing
                , issues =
                    RemoteData.map
                        (List.map
                            (\i ->
                                if i.id == updated.id then
                                    updated

                                else
                                    i
                            )
                        )
                        model.issues
                , feedback = Just ( "alert-ok", "Campaign \"" ++ updated.subject ++ "\" queued for delivery." )
              }
            , Cmd.none
            )

        PublishedIssue (Err err) ->
            ( { model
                | busyIssueId = Nothing
                , feedback = Just ( "alert-bad", "Send failed: " ++ Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


view : String -> Bootstrap -> Model -> Html Msg
view origin bootstrap model =
    div [ class "page-wrap" ]
        [ Page.Content.viewSubNav Route.Issues
        , Ui.pageHeader
            "Campaigns"
            (if bootstrap.whatsappEnabled then
                "A campaign is one broadcast update. Send it to one or more subscriber lists across Email, WhatsApp, or WhatsApp Channels. A digest can create it automatically."

             else
                "A campaign is one newsletter update. Send it to one or more subscriber lists. A digest can create it automatically."
            )
            [ button [ type_ "button", class "btn btn-primary", onClick OpenNewForm ] [ text "New Campaign" ] ]
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if model.showForm then
            viewEditor origin bootstrap model

          else
            text ""
        , viewTestSendBar bootstrap model
        , viewIssuesTable bootstrap model
        ]


viewTestSendBar : Bootstrap -> Model -> Html Msg
viewTestSendBar bootstrap model =
    let
        placeholderEmail =
            bootstrap.user
                |> Maybe.map .email
                |> Maybe.withDefault "editor@example.com"
    in
    div [ class "card" ]
        [ div [ class "form-grid" ]
            [ div [ class "field field-full" ]
                [ label [] [ text "Test Send Recipient (optional — defaults to your account email)" ]
                , input
                    [ class "input"
                    , type_ "email"
                    , placeholder placeholderEmail
                    , value model.testEmail
                    , onInput SetTestEmail
                    ]
                    []
                ]
            ]
        ]


viewEditor : String -> Bootstrap -> Model -> Html Msg
viewEditor origin bootstrap model =
    let
        outputs =
            RemoteData.withDefault [] model.outputs
                |> List.filter (\o -> Types.canDraftOutput bootstrap.user bootstrap.permissions o.id)
    in
    div [ class "card" ]
        [ h2 []
            [ text
                (case model.editingId of
                    Just _ ->
                        "Edit Campaign"

                    Nothing ->
                        "New Campaign"
                )
            ]
        , form [ onSubmit SubmitForm ]
            [ div [ class "form-grid" ]
                [ div [ class "field field-full" ]
                    [ label [] [ text "Subject" ]
                    , input [ class "input", type_ "text", required True, placeholder "Weekly news", value model.subject, onInput SetSubject ] []
                    ]
                , div [ class "field field-full" ]
                    [ label [] [ text "Subscriber Lists" ]
                    , if List.isEmpty outputs then
                        p [ class "muted small" ] [ text "Create a subscriber list before sending a campaign." ]

                      else
                        div [ class "check-group" ]
                            (List.map
                                (\o ->
                                    label [ class "check-label" ]
                                        [ input
                                            [ type_ "checkbox"
                                            , checked (List.member o.id model.selectedOutputIds)
                                            , onCheck (\_ -> ToggleOutput o.id)
                                            ]
                                            []
                                        , span [] [ text o.name ]
                                        ]
                                )
                                outputs
                            )
                    ]
                , div [ class "field field-full" ]
                    [ div [ class "card-header", Html.Attributes.style "margin-bottom" "6px" ]
                        [ label [] [ text "Body (Markdown)" ]
                        , button
                            [ type_ "button"
                            , class "btn btn-sm"
                            , disabled model.uploadingImage
                            , onClick (PickImage origin)
                            ]
                            [ text
                                (if model.uploadingImage then
                                    "Uploading…"

                                 else
                                    "Upload image"
                                )
                            ]
                        ]
                    , textarea
                        [ class "textarea"
                        , required True
                        , placeholder "# Hello readers\n\nWrite your campaign in Markdown…"
                        , value model.bodyMarkdown
                        , onInput SetBodyMarkdown
                        ]
                        []
                    ]
                , div [ class "field field-full" ]
                    [ label [] [ text "WhatsApp Variant (optional)" ]
                    , textarea
                        [ class "textarea"
                        , placeholder "Optional plain-text override for WhatsApp subscribers (defaults to Subject + Markdown)"
                        , value model.waBodyText
                        , onInput SetWaBodyText
                        ]
                        []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "WhatsApp Template Name (optional)" ]
                    , input [ class "input", type_ "text", placeholder "weekly_digest", value model.waTemplateName, onInput SetWaTemplateName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "WhatsApp Template Language" ]
                    , input [ class "input", type_ "text", placeholder "en", value model.waTemplateLang, onInput SetWaTemplateLang ] []
                    ]
                , div [ class "field field-full" ]
                    [ label [] [ text "Instagram Caption (optional)" ]
                    , textarea
                        [ class "textarea"
                        , placeholder "Optional Instagram caption override (up to 2,200 chars; defaults to Subject + Markdown)"
                        , value model.igCaption
                        , onInput SetIgCaption
                        ]
                        []
                    ]
                , div [ class "field field-full" ]
                    [ label [] [ text "Instagram Image URLs (1–10 public https:// URLs, one per line; falls back to Markdown images)" ]
                    , textarea
                        [ class "textarea"
                        , placeholder "https://lists.example.com/media/poster.jpg"
                        , value model.igMediaUrls
                        , onInput SetIgMediaUrls
                        ]
                        []
                    ]
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick CloseForm ] [ text "Cancel" ]
                , button [ type_ "submit", class "btn btn-primary", disabled (model.saving || List.isEmpty model.selectedOutputIds) ]
                    [ text
                        (if model.saving then
                            "Saving…"

                         else
                            "Save Campaign"
                        )
                    ]
                ]
            ]
        ]


viewIssuesTable : Bootstrap -> Model -> Html Msg
viewIssuesTable bootstrap model =
    let
        outputs =
            RemoteData.withDefault [] model.outputs
    in
    case model.issues of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading campaigns…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading campaigns…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success issues ->
            div [ class "card" ]
                [ if List.isEmpty issues then
                    Ui.emptyState "Write a campaign or set up a digest to create one automatically."

                  else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Subject" ]
                                    , th [] [ text "Subscriber Lists" ]
                                    , th [] [ text "Status" ]
                                    , th [] [ text "Delivery" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody [] (List.map (viewIssueRow bootstrap outputs model.busyIssueId) issues)
                            ]
                        ]
                ]


viewIssueRow : Bootstrap -> List OutputChannel -> Maybe String -> Issue -> Html Msg
viewIssueRow bootstrap outputs busyId issue =
    let
        isBusy =
            busyId == Just issue.id

        canPublish =
            Types.canPublishAllOutputs bootstrap.user bootstrap.permissions issue.outputIds

        isSent =
            issue.status == "sent" || issue.status == "sending"

        outputName oid =
            outputs
                |> List.filter (\o -> o.id == oid)
                |> List.head
                |> Maybe.map .name
                |> Maybe.withDefault oid
    in
    tr []
        [ td [] [ text issue.subject ]
        , td []
            [ div [ class "row-actions" ]
                (List.map (\oid -> Ui.badge "" (outputName oid)) issue.outputIds)
            ]
        , td []
            [ case issue.status of
                "sent" ->
                    Ui.badge "badge-ok" "sent"

                "sending" ->
                    Ui.badge "badge-warn" "sending"

                "failed" ->
                    Ui.badge "badge-bad" "failed"

                _ ->
                    Ui.badge "badge-draft" issue.status
            ]
        , td [ class "mono small" ]
            [ text (String.fromInt issue.sentCount ++ " / " ++ String.fromInt issue.totalRecipients) ]
        , td []
            [ div [ class "row-actions" ]
                [ button [ type_ "button", class "btn btn-sm", disabled (isBusy || issue.status /= "draft"), onClick (OpenEditForm issue) ] [ text "Edit" ]
                , button [ type_ "button", class "btn btn-sm", disabled isBusy, onClick (TestSendIssue issue.id) ] [ text "Test Send" ]
                , if canPublish then
                    button
                        [ type_ "button"
                        , class "btn btn-sm btn-primary"
                        , disabled (isBusy || isSent || List.isEmpty issue.outputIds)
                        , onClick (PublishIssue issue.id)
                        ]
                        [ text "Send" ]

                  else
                    button
                        [ type_ "button"
                        , class "btn btn-sm"
                        , disabled True
                        , title "You need permission to publish to each selected subscriber list"
                        ]
                        [ text "Send" ]
                , button [ type_ "button", class "btn btn-sm btn-danger", disabled (isBusy || issue.status == "sending"), onClick (DeleteIssue issue.id) ] [ text "Delete" ]
                ]
            ]
        ]
