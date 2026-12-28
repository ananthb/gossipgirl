module Page.Inputs exposing (Model, Msg, init, load, update, view)

{-| Read-only Hugo/Git content inputs management and Test Fetch preview.
-}

import Api
import Html exposing (Html, a, button, code, div, form, h2, h3, input, label, li, option, p, select, span, table, tbody, td, text, th, thead, tr, ul)
import Html.Attributes exposing (class, disabled, href, placeholder, rel, required, selected, target, type_, value)
import Html.Events exposing (onClick, onInput, onSubmit)
import Http
import Page.Content
import RemoteData exposing (WebData)
import Route
import Types exposing (Bootstrap, InputSource, TestFetchResult)
import Ui


type alias Model =
    { orgId : String
    , inputs : WebData (List InputSource)
    , showForm : Bool
    , name : String
    , provider : String
    , baseUrl : String
    , repo : String
    , branch : String
    , contentGlob : String
    , siteBaseUrl : String
    , token : String
    , saving : Bool
    , testingId : Maybe String
    , testResult : Maybe TestFetchResult
    , feedback : Maybe ( String, String )
    }


type Msg
    = GotInputs (Result Http.Error (List InputSource))
    | ToggleForm
    | SetName String
    | SetProvider String
    | SetBaseUrl String
    | SetRepo String
    | SetBranch String
    | SetContentGlob String
    | SetSiteBaseUrl String
    | SetToken String
    | SubmitCreate
    | CreatedInput (Result Http.Error InputSource)
    | DeleteInput String
    | DeletedInput String (Result Http.Error ())
    | RunTestFetch String
    | GotTestFetch (Result Http.Error TestFetchResult)
    | DismissFeedback


init : Model
init =
    { orgId = ""
    , inputs = RemoteData.NotAsked
    , showForm = False
    , name = ""
    , provider = "github"
    , baseUrl = "https://api.github.com"
    , repo = ""
    , branch = "main"
    , contentGlob = "content/posts"
    , siteBaseUrl = ""
    , token = ""
    , saving = False
    , testingId = Nothing
    , testResult = Nothing
    , feedback = Nothing
    }


load : String -> Model -> ( Model, Cmd Msg )
load orgId model =
    ( { model | orgId = orgId, inputs = RemoteData.Loading }
    , Api.getInputs orgId GotInputs
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        GotInputs result ->
            ( { model | inputs = RemoteData.fromResult result }, Cmd.none )

        ToggleForm ->
            ( { model | showForm = not model.showForm, feedback = Nothing }, Cmd.none )

        SetName v ->
            ( { model | name = v }, Cmd.none )

        SetProvider v ->
            let
                defaultBase =
                    if v == "github" then
                        "https://api.github.com"

                    else if model.baseUrl == "https://api.github.com" then
                        "https://git.example.com"

                    else
                        model.baseUrl
            in
            ( { model | provider = v, baseUrl = defaultBase }, Cmd.none )

        SetBaseUrl v ->
            ( { model | baseUrl = v }, Cmd.none )

        SetRepo v ->
            ( { model | repo = v }, Cmd.none )

        SetBranch v ->
            ( { model | branch = v }, Cmd.none )

        SetContentGlob v ->
            ( { model | contentGlob = v }, Cmd.none )

        SetSiteBaseUrl v ->
            ( { model | siteBaseUrl = v }, Cmd.none )

        SetToken v ->
            ( { model | token = v }, Cmd.none )

        SubmitCreate ->
            ( { model | saving = True, feedback = Nothing }
            , Api.createInput
                { orgId = model.orgId
                , name = String.trim model.name
                , provider = model.provider
                , baseUrl = String.trim model.baseUrl
                , repo = String.trim model.repo
                , branch = String.trim model.branch
                , contentGlob = String.trim model.contentGlob
                , siteBaseUrl = String.trim model.siteBaseUrl
                , token = model.token
                }
                CreatedInput
            )

        CreatedInput (Ok created) ->
            let
                updated =
                    RemoteData.map (\xs -> created :: xs) model.inputs
            in
            ( { model
                | inputs = updated
                , saving = False
                , showForm = False
                , name = ""
                , repo = ""
                , token = ""
                , feedback = Just ( "alert-ok", "Feed \"" ++ created.name ++ "\" created." )
              }
            , Cmd.none
            )

        CreatedInput (Err err) ->
            ( { model
                | saving = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteInput id ->
            ( { model | feedback = Nothing }
            , Api.deleteInput id (DeletedInput id)
            )

        DeletedInput id (Ok ()) ->
            ( { model
                | inputs = RemoteData.map (List.filter (\i -> i.id /= id)) model.inputs
                , testResult =
                    case model.testResult of
                        Just r ->
                            if r.inputId == id then
                                Nothing

                            else
                                Just r

                        Nothing ->
                            Nothing
                , feedback = Just ( "alert-ok", "Feed deleted." )
              }
            , Cmd.none
            )

        DeletedInput _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        RunTestFetch id ->
            ( { model | testingId = Just id, feedback = Nothing }
            , Api.testInput id GotTestFetch
            )

        GotTestFetch (Ok result) ->
            ( { model
                | testingId = Nothing
                , testResult = Just result
                , feedback = Just ( "alert-ok", "Fetched " ++ String.fromInt (List.length result.items) ++ " matching item(s)." )
              }
            , Cmd.none
            )

        GotTestFetch (Err err) ->
            ( { model
                | testingId = Nothing
                , feedback = Just ( "alert-bad", "Test fetch failed: " ++ Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


view : Bootstrap -> Model -> Html Msg
view bootstrap model =
    let
        isAdmin =
            bootstrap.user |> Maybe.map .isAdmin |> Maybe.withDefault False
    in
    div [ class "page-wrap" ]
        [ Page.Content.viewSubNav Route.Inputs
        , Ui.pageHeader
            "Feeds"
            "Connect a GitHub or Forgejo repository to pull posts and events into your digests."
            (if isAdmin then
                [ button [ type_ "button", class "btn btn-primary", onClick ToggleForm ]
                    [ text
                        (if model.showForm then
                            "Cancel"

                         else
                            "Add Feed"
                        )
                    ]
                ]

             else
                []
            )
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if isAdmin && model.showForm then
            viewCreateForm model

          else
            text ""
        , viewInputsTable isAdmin model
        , case model.testResult of
            Just res ->
                viewTestResult res

            Nothing ->
                text ""
        ]


viewCreateForm : Model -> Html Msg
viewCreateForm model =
    div [ class "card" ]
        [ h2 [] [ text "New Feed" ]
        , form [ onSubmit SubmitCreate ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "Display Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Engineering Blog", value model.name, onInput SetName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Provider" ]
                    , select [ class "select", onInput SetProvider ]
                        [ option [ value "github", selected (model.provider == "github") ] [ text "GitHub" ]
                        , option [ value "forgejo", selected (model.provider == "forgejo") ] [ text "Forgejo" ]
                        ]
                    ]
                , div [ class "field" ]
                    [ label [] [ text "API Base URL" ]
                    , input [ class "input", type_ "url", required True, placeholder "https://api.github.com", value model.baseUrl, onInput SetBaseUrl ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Repository (owner/name)" ]
                    , input [ class "input", type_ "text", required True, placeholder "org/site-repo", value model.repo, onInput SetRepo ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Branch" ]
                    , input [ class "input", type_ "text", required True, placeholder "main", value model.branch, onInput SetBranch ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Content Folder" ]
                    , input [ class "input mono", type_ "text", required True, placeholder "content/posts", value model.contentGlob, onInput SetContentGlob ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Public Site Base URL" ]
                    , input [ class "input", type_ "url", required True, placeholder "https://example.com", value model.siteBaseUrl, onInput SetSiteBaseUrl ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Access Token (optional)" ]
                    , input [ class "input", type_ "password", placeholder "Optional token for private repos", value model.token, onInput SetToken ] []
                    ]
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick ToggleForm ] [ text "Cancel" ]
                , button [ type_ "submit", class "btn btn-primary", disabled model.saving ]
                    [ text
                        (if model.saving then
                            "Saving…"

                         else
                            "Create Feed"
                        )
                    ]
                ]
            ]
        ]


viewInputsTable : Bool -> Model -> Html Msg
viewInputsTable isAdmin model =
    case model.inputs of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading feeds…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading feeds…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success inputs ->
            div [ class "card" ]
                [ if List.isEmpty inputs then
                    Ui.emptyState "Add a feed to start collecting posts and events."

                  else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Feed" ]
                                    , th [] [ text "Provider" ]
                                    , th [] [ text "Repository & Folder" ]
                                    , th [] [ text "Site URL" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody [] (List.map (viewInputRow isAdmin model.testingId) inputs)
                            ]
                        ]
                ]


viewInputRow : Bool -> Maybe String -> InputSource -> Html Msg
viewInputRow isAdmin testingId item =
    let
        isTesting =
            testingId == Just item.id
    in
    tr []
        [ td []
            [ div []
                [ text
                    (if String.isEmpty item.name then
                        item.repo

                     else
                        item.name
                    )
                ]
            , Ui.permBadge "read"
            ]
        , td [] [ Ui.badge "" item.provider ]
        , td []
            [ div [ class "mono small" ] [ text (item.repo ++ " @ " ++ item.branch) ]
            , div [ class "muted mono small" ] [ text item.contentGlob ]
            ]
        , td [ class "small" ] [ text item.siteBaseUrl ]
        , td []
            [ div [ class "row-actions" ]
                [ button
                    [ type_ "button"
                    , class "btn btn-sm"
                    , disabled isTesting
                    , onClick (RunTestFetch item.id)
                    ]
                    [ text
                        (if isTesting then
                            "Fetching…"

                         else
                            "Test Fetch"
                        )
                    ]
                , button
                    [ type_ "button"
                    , class "btn btn-sm btn-danger"
                    , disabled (not isAdmin)
                    , onClick (DeleteInput item.id)
                    ]
                    [ text "Delete" ]
                ]
            ]
        ]


viewTestResult : TestFetchResult -> Html Msg
viewTestResult res =
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ h2 [] [ text "Test Fetch Preview" ]
            , span [ class "badge badge-ok" ] [ text (String.fromInt (List.length res.items) ++ " matched") ]
            ]
        , if List.isEmpty res.items then
            Ui.emptyState "No items matched the configured glob pattern."

          else
            ul []
                (List.map
                    (\item ->
                        li []
                            [ h3 []
                                [ if String.isEmpty item.url then
                                    text item.title

                                  else
                                    a [ href item.url, target "_blank", rel "noopener noreferrer" ] [ text item.title ]
                                ]
                            , p [ class "muted small" ]
                                [ text item.date
                                , if String.isEmpty item.path then
                                    text ""

                                  else
                                    span [] [ text " · ", code [] [ text item.path ] ]
                                ]
                            , if String.isEmpty item.summary then
                                text ""

                              else
                                p [ class "small" ] [ text item.summary ]
                            ]
                    )
                    res.items
                )
        ]
