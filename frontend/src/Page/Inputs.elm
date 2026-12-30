module Page.Inputs exposing (Model, Msg, init, load, update, view)

{-| Read-only Hugo/Git content inputs management and Test Fetch preview.
-}

import Api
import Html exposing (Html, a, button, code, div, form, h2, h3, input, label, li, option, p, select, span, table, tbody, td, text, th, thead, tr, ul)
import Html.Attributes exposing (class, disabled, href, placeholder, rel, required, selected, target, type_, value)
import Html.Events exposing (onClick, onInput, onSubmit)
import Http
import Json.Encode as E
import Page.Content
import RemoteData exposing (WebData)
import Route
import Types exposing (Bootstrap, InputSource, SenderAccount, TestFetchResult)
import Ui


type alias Model =
    { orgId : String
    , inputs : WebData (List InputSource)
    , accounts : WebData (List SenderAccount)
    , showForm : Bool
    , kind : String
    , accountId : String
    , name : String
    , provider : String
    , baseUrl : String
    , repo : String
    , branch : String
    , contentGlob : String
    , siteBaseUrl : String
    , igUserId : String
    , phoneNumberId : String
    , allowedSenders : String
    , channelId : String
    , token : String
    , saving : Bool
    , testingId : Maybe String
    , testResult : Maybe TestFetchResult
    , feedback : Maybe ( String, String )
    }


type Msg
    = GotInputs (Result Http.Error (List InputSource))
    | GotAccounts (Result Http.Error (List SenderAccount))
    | ToggleForm
    | SetKind String
    | SetAccountId String
    | SetName String
    | SetProvider String
    | SetBaseUrl String
    | SetRepo String
    | SetBranch String
    | SetContentGlob String
    | SetSiteBaseUrl String
    | SetIgUserId String
    | SetPhoneNumberId String
    | SetAllowedSenders String
    | SetChannelId String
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
    , accounts = RemoteData.NotAsked
    , showForm = False
    , kind = "hugo_git"
    , accountId = ""
    , name = ""
    , provider = "github"
    , baseUrl = "https://api.github.com"
    , repo = ""
    , branch = "main"
    , contentGlob = "content/posts"
    , siteBaseUrl = ""
    , igUserId = ""
    , phoneNumberId = ""
    , allowedSenders = ""
    , channelId = ""
    , token = ""
    , saving = False
    , testingId = Nothing
    , testResult = Nothing
    , feedback = Nothing
    }


load : String -> Model -> ( Model, Cmd Msg )
load orgId model =
    ( { model | orgId = orgId, inputs = RemoteData.Loading, accounts = RemoteData.Loading }
    , Cmd.batch
        [ Api.getInputs orgId GotInputs
        , Api.getAccounts orgId GotAccounts
        ]
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        GotInputs result ->
            ( { model | inputs = RemoteData.fromResult result }, Cmd.none )

        GotAccounts result ->
            ( { model | accounts = RemoteData.fromResult result }, Cmd.none )

        ToggleForm ->
            ( { model | showForm = not model.showForm, feedback = Nothing }, Cmd.none )

        SetKind v ->
            ( { model | kind = v, accountId = "" }, Cmd.none )

        SetAccountId v ->
            ( { model | accountId = v }, Cmd.none )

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

        SetIgUserId v ->
            ( { model | igUserId = v }, Cmd.none )

        SetPhoneNumberId v ->
            ( { model | phoneNumberId = v }, Cmd.none )

        SetAllowedSenders v ->
            ( { model | allowedSenders = v }, Cmd.none )

        SetChannelId v ->
            ( { model | channelId = v }, Cmd.none )

        SetToken v ->
            ( { model | token = v }, Cmd.none )

        SubmitCreate ->
            let
                configVal =
                    case model.kind of
                        "instagram_graph" ->
                            E.object
                                ((if String.isEmpty (String.trim model.igUserId) then
                                    []

                                  else
                                    [ ( "igUserId", E.string (String.trim model.igUserId) ) ]
                                 )
                                    ++ [ ( "limit", E.int 25 ) ]
                                )

                        "whatsapp_inbound" ->
                            let
                                senders =
                                    model.allowedSenders
                                        |> String.split ","
                                        |> List.map String.trim
                                        |> List.filter (not << String.isEmpty)
                            in
                            E.object
                                ((if String.isEmpty (String.trim model.phoneNumberId) then
                                    []

                                  else
                                    [ ( "phoneNumberId", E.string (String.trim model.phoneNumberId) ) ]
                                 )
                                    ++ [ ( "allowedSenders", E.list E.string senders )
                                       , ( "limit", E.int 25 )
                                       ]
                                )

                        "whatsapp_channel" ->
                            E.object
                                [ ( "apiBase", E.string (String.trim model.baseUrl) )
                                , ( "channelId", E.string (String.trim model.channelId) )
                                , ( "limit", E.int 25 )
                                ]

                        _ ->
                            E.object
                                [ ( "provider", E.string model.provider )
                                , ( "apiBase", E.string (String.trim model.baseUrl) )
                                , ( "repo", E.string (String.trim model.repo) )
                                , ( "branch", E.string (String.trim model.branch) )
                                , ( "contentPaths", E.list E.string [ String.trim model.contentGlob ] )
                                , ( "siteBaseUrl", E.string (String.trim model.siteBaseUrl) )
                                ]

                maybeAccountId =
                    if String.isEmpty (String.trim model.accountId) then
                        Nothing

                    else
                        Just (String.trim model.accountId)
            in
            ( { model | saving = True, feedback = Nothing }
            , Api.createInput
                { orgId = model.orgId
                , name = String.trim model.name
                , kind = model.kind
                , accountId = maybeAccountId
                , config = configVal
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
    let
        accts =
            RemoteData.withDefault [] model.accounts

        matchingAccounts =
            case model.kind of
                "instagram_graph" ->
                    List.filter (\a -> a.channel == "instagram") accts

                "whatsapp_inbound" ->
                    List.filter (\a -> a.channel == "whatsapp") accts

                "whatsapp_channel" ->
                    List.filter (\a -> a.channel == "whatsapp_channel") accts

                _ ->
                    []
    in
    div [ class "card" ]
        [ h2 [] [ text "New Feed" ]
        , form [ onSubmit SubmitCreate ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "Display Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Engineering Blog / Instagram Feed", value model.name, onInput SetName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Feed Type" ]
                    , select [ class "select", onInput SetKind ]
                        [ option [ value "hugo_git", selected (model.kind == "hugo_git") ] [ text "Hugo Git Repo (GitHub / Forgejo)" ]
                        , option [ value "instagram_graph", selected (model.kind == "instagram_graph") ] [ text "Instagram Business Feed" ]
                        , option [ value "whatsapp_inbound", selected (model.kind == "whatsapp_inbound") ] [ text "WhatsApp Inbound Capture (WABA)" ]
                        , option [ value "whatsapp_channel", selected (model.kind == "whatsapp_channel") ] [ text "WhatsApp Channel / Group Bridge" ]
                        ]
                    ]
                ]
            , case model.kind of
                "instagram_graph" ->
                    div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label [] [ text "Connected Instagram Account (optional)" ]
                            , select [ class "select", onInput SetAccountId ]
                                (option [ value "", selected (model.accountId == "") ] [ text "— Manual IG User ID & Token —" ]
                                    :: List.map
                                        (\a ->
                                            option [ value a.id, selected (model.accountId == a.id) ]
                                                [ text (a.name ++ " (" ++ a.displayAddress ++ ")") ]
                                        )
                                        matchingAccounts
                                )
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Instagram Business User ID (if not using connected account)" ]
                            , input [ class "input mono", type_ "text", placeholder "17841400000000000", value model.igUserId, onInput SetIgUserId ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Access Token (optional override)" ]
                            , input [ class "input", type_ "password", placeholder "EAA...", value model.token, onInput SetToken ] []
                            ]
                        ]

                "whatsapp_inbound" ->
                    div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label [] [ text "Connected WhatsApp Account (optional)" ]
                            , select [ class "select", onInput SetAccountId ]
                                (option [ value "", selected (model.accountId == "") ] [ text "— Enter Phone Number ID manually —" ]
                                    :: List.map
                                        (\a ->
                                            option [ value a.id, selected (model.accountId == a.id) ]
                                                [ text (a.name ++ " (" ++ a.displayAddress ++ ")") ]
                                        )
                                        matchingAccounts
                                )
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Meta Phone Number ID (optional if account selected)" ]
                            , input [ class "input mono", type_ "text", placeholder "123456789012345", value model.phoneNumberId, onInput SetPhoneNumberId ] []
                            ]
                        , div [ class "field field-full" ]
                            [ label [] [ text "Allowed Editor Phone Numbers (comma-separated E.164)" ]
                            , input [ class "input mono", type_ "text", required True, placeholder "+919876543210, +14155550199", value model.allowedSenders, onInput SetAllowedSenders ] []
                            ]
                        ]

                "whatsapp_channel" ->
                    div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label [] [ text "Bridge API Base URL" ]
                            , input [ class "input", type_ "url", required True, placeholder "https://wa-gateway.example.com/api", value model.baseUrl, onInput SetBaseUrl ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Channel / Group ID" ]
                            , input [ class "input mono", type_ "text", required True, placeholder "120363000000000000@newsletter", value model.channelId, onInput SetChannelId ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Bridge Bearer Token (optional)" ]
                            , input [ class "input", type_ "password", placeholder "Optional bridge auth token", value model.token, onInput SetToken ] []
                            ]
                        ]

                _ ->
                    div [ class "form-grid" ]
                        [ div [ class "field" ]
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
        , td []
            [ Ui.badge ""
                (case item.kind of
                    "instagram_graph" ->
                        "instagram"

                    "whatsapp_inbound" ->
                        "whatsapp inbound"

                    "whatsapp_channel" ->
                        "whatsapp channel"

                    _ ->
                        item.provider
                )
            ]
        , td []
            (case item.kind of
                "instagram_graph" ->
                    [ div [ class "mono small" ]
                        [ text
                            (if String.isEmpty item.igUserId then
                                "Connected Instagram Account"

                             else
                                "IG " ++ item.igUserId
                            )
                        ]
                    ]

                "whatsapp_inbound" ->
                    [ div [ class "mono small" ] [ text (String.join ", " item.allowedSenders) ]
                    , div [ class "muted small" ] [ text "Webhook inbound capture" ]
                    ]

                "whatsapp_channel" ->
                    [ div [ class "mono small" ] [ text item.channelId ]
                    , div [ class "muted mono small" ] [ text item.baseUrl ]
                    ]

                _ ->
                    [ div [ class "mono small" ] [ text (item.repo ++ " @ " ++ item.branch) ]
                    , div [ class "muted mono small" ] [ text item.contentGlob ]
                    ]
            )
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
