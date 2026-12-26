module Page.Outputs exposing (Model, Msg, init, load, update, view)

{-| Write-only Email outputs management and embeddable `site-signup.js` HTML snippets.
-}

import Api
import Html exposing (Html, button, div, form, h2, input, label, option, p, pre, select, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (class, disabled, placeholder, required, selected, type_, value)
import Html.Events exposing (onClick, onInput, onSubmit)
import Http
import Ports
import RemoteData exposing (WebData)
import Types exposing (OutputChannel)
import Ui


type alias Model =
    { outputs : WebData (List OutputChannel)
    , showForm : Bool
    , name : String
    , description : String
    , fromEmail : String
    , optin : String
    , saving : Bool
    , snippetOutputId : Maybe String
    , copiedId : Maybe String
    , feedback : Maybe ( String, String )
    }


type Msg
    = GotOutputs (Result Http.Error (List OutputChannel))
    | ToggleForm
    | SetName String
    | SetDescription String
    | SetFromEmail String
    | SetOptin String
    | SubmitCreate
    | CreatedOutput (Result Http.Error OutputChannel)
    | DeleteOutput String
    | DeletedOutput String (Result Http.Error ())
    | ToggleSnippet String
    | CopySnippet String String
    | DismissFeedback


init : Model
init =
    { outputs = RemoteData.NotAsked
    , showForm = False
    , name = ""
    , description = ""
    , fromEmail = "hello@example.com"
    , optin = "double"
    , saving = False
    , snippetOutputId = Nothing
    , copiedId = Nothing
    , feedback = Nothing
    }


load : Model -> ( Model, Cmd Msg )
load model =
    ( { model | outputs = RemoteData.Loading }
    , Api.getOutputs GotOutputs
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        GotOutputs result ->
            ( { model | outputs = RemoteData.fromResult result }, Cmd.none )

        ToggleForm ->
            ( { model | showForm = not model.showForm, feedback = Nothing }, Cmd.none )

        SetName v ->
            ( { model | name = v }, Cmd.none )

        SetDescription v ->
            ( { model | description = v }, Cmd.none )

        SetFromEmail v ->
            ( { model | fromEmail = v }, Cmd.none )

        SetOptin v ->
            ( { model | optin = v }, Cmd.none )

        SubmitCreate ->
            ( { model | saving = True, feedback = Nothing }
            , Api.createOutput
                { name = String.trim model.name
                , description = String.trim model.description
                , fromEmail = String.trim model.fromEmail
                , optin = model.optin
                }
                CreatedOutput
            )

        CreatedOutput (Ok created) ->
            ( { model
                | outputs = RemoteData.map (\xs -> created :: xs) model.outputs
                , saving = False
                , showForm = False
                , name = ""
                , description = ""
                , feedback = Just ( "alert-ok", "Email output \"" ++ created.name ++ "\" created." )
              }
            , Cmd.none
            )

        CreatedOutput (Err err) ->
            ( { model
                | saving = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteOutput id ->
            ( { model | feedback = Nothing }
            , Api.deleteOutput id (DeletedOutput id)
            )

        DeletedOutput id (Ok ()) ->
            ( { model
                | outputs = RemoteData.map (List.filter (\o -> o.id /= id)) model.outputs
                , snippetOutputId =
                    if model.snippetOutputId == Just id then
                        Nothing

                    else
                        model.snippetOutputId
                , feedback = Just ( "alert-ok", "Email output deleted." )
              }
            , Cmd.none
            )

        DeletedOutput _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        ToggleSnippet id ->
            ( { model
                | snippetOutputId =
                    if model.snippetOutputId == Just id then
                        Nothing

                    else
                        Just id
                , copiedId = Nothing
              }
            , Cmd.none
            )

        CopySnippet id snippet ->
            ( { model | copiedId = Just id }
            , Ports.copyText snippet
            )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


embedSnippet : OutputChannel -> String
embedSnippet output =
    String.join "\n"
        [ "<form data-site-signup>"
        , "  <input type=\"email\" name=\"email\" required placeholder=\"you@example.com\" />"
        , "  <input type=\"hidden\" name=\"l\" value=\"" ++ output.id ++ "\" />"
        , "  <div data-signup-challenge></div>"
        , "  <button type=\"submit\">Subscribe</button>"
        , "  <p data-signup-status aria-live=\"polite\"></p>"
        , "</form>"
        , "<script src=\"https://news.example.com/site-signup.js\" defer></script>"
        ]


view : Model -> Html Msg
view model =
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "Outputs"
            "Write-only email publication lists with drop-in Turnstile signup forms."
            [ button [ type_ "button", class "btn btn-primary", onClick ToggleForm ]
                [ text
                    (if model.showForm then
                        "Cancel"

                     else
                        "New Output"
                    )
                ]
            ]
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if model.showForm then
            viewCreateForm model

          else
            text ""
        , viewOutputsTable model
        ]


viewCreateForm : Model -> Html Msg
viewCreateForm model =
    div [ class "card" ]
        [ h2 [] [ text "New Email Output" ]
        , form [ onSubmit SubmitCreate ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "List Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Weekly Dispatch", value model.name, onInput SetName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "From Email" ]
                    , input [ class "input", type_ "email", required True, placeholder "hello@example.com", value model.fromEmail, onInput SetFromEmail ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Opt-in Mode" ]
                    , select [ class "select", onInput SetOptin ]
                        [ option [ value "double", selected (model.optin == "double") ] [ text "Double opt-in (recommended)" ]
                        , option [ value "single", selected (model.optin == "single") ] [ text "Single opt-in" ]
                        ]
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Description" ]
                    , input [ class "input", type_ "text", placeholder "Weekly curated stories and updates", value model.description, onInput SetDescription ] []
                    ]
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick ToggleForm ] [ text "Cancel" ]
                , button [ type_ "submit", class "btn btn-primary", disabled model.saving ]
                    [ text
                        (if model.saving then
                            "Creating…"

                         else
                            "Create Output"
                        )
                    ]
                ]
            ]
        ]


viewOutputsTable : Model -> Html Msg
viewOutputsTable model =
    case model.outputs of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading outputs…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading outputs…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success outputs ->
            div [ class "card" ]
                [ if List.isEmpty outputs then
                    Ui.emptyState "No email outputs yet. Create an output list to start collecting subscribers and publishing issues."

                  else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Output" ]
                                    , th [] [ text "From" ]
                                    , th [] [ text "Opt-in" ]
                                    , th [] [ text "Subscribers" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody [] (List.concatMap (viewOutputRows model) outputs)
                            ]
                        ]
                ]


viewOutputRows : Model -> OutputChannel -> List (Html Msg)
viewOutputRows model item =
    let
        isOpen =
            model.snippetOutputId == Just item.id

        snippet =
            embedSnippet item

        isCopied =
            model.copiedId == Just item.id
    in
    tr []
        [ td []
            [ div [] [ text item.name ]
            , if String.isEmpty item.description then
                text ""

              else
                p [ class "muted small" ] [ text item.description ]
            ]
        , td [ class "mono small" ] [ text item.fromEmail ]
        , td [] [ Ui.badge "" item.optin ]
        , td [] [ span [ class "mono" ] [ text (String.fromInt item.subscriberCount) ] ]
        , td []
            [ div [ class "row-actions" ]
                [ button [ type_ "button", class "btn btn-sm", onClick (ToggleSnippet item.id) ]
                    [ text
                        (if isOpen then
                            "Hide Embed"

                         else
                            "Embed HTML"
                        )
                    ]
                , button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteOutput item.id) ] [ text "Delete" ]
                ]
            ]
        ]
        :: (if isOpen then
                [ tr []
                    [ td [ Html.Attributes.colspan 5 ]
                        [ div [ class "preview-panel" ]
                            [ div [ class "card-header" ]
                                [ span [ class "small muted" ] [ text "Drop-in signup form (replace https://news.example.com with your GossipGirl URL)" ]
                                , button [ type_ "button", class "btn btn-sm btn-primary", onClick (CopySnippet item.id snippet) ]
                                    [ text
                                        (if isCopied then
                                            "Copied!"

                                         else
                                            "Copy Snippet"
                                        )
                                    ]
                                ]
                            , pre [ class "code-box" ] [ text snippet ]
                            ]
                        ]
                    ]
                ]

            else
                []
           )
