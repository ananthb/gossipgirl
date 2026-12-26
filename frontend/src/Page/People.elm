module Page.People exposing (Model, Msg, Tab(..), init, load, update, view)

{-| People directory: Subscribers tab and admin-only Team permissions tab.
-}

import Api
import Dict exposing (Dict)
import Html exposing (Html, button, div, form, h2, h3, input, label, p, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (checked, class, disabled, placeholder, required, type_, value)
import Html.Events exposing (onCheck, onClick, onInput, onSubmit)
import Http
import RemoteData exposing (WebData)
import Types exposing (Bootstrap, InputSource, OutputChannel, Permissions, Subscriber, TeamUser)
import Ui


type Tab
    = SubscribersTab
    | TeamTab


type alias Model =
    { activeTab : Tab
    , subscribers : WebData (List Subscriber)
    , users : WebData (List TeamUser)
    , inputs : WebData (List InputSource)
    , outputs : WebData (List OutputChannel)
    , showAddSubscriber : Bool
    , subEmail : String
    , subName : String
    , subOutputIds : List String
    , savingSub : Bool
    , editedPerms : Dict String Permissions
    , savingUserId : Maybe String
    , feedback : Maybe ( String, String )
    }


type Msg
    = SelectTab Tab
    | GotSubscribers (Result Http.Error (List Subscriber))
    | GotUsers (Result Http.Error (List TeamUser))
    | GotInputs (Result Http.Error (List InputSource))
    | GotOutputs (Result Http.Error (List OutputChannel))
    | ToggleAddSubscriber
    | SetSubEmail String
    | SetSubName String
    | ToggleSubOutput String
    | SubmitAddSubscriber
    | CreatedSubscriber (Result Http.Error Subscriber)
    | DeleteSubscriber String
    | DeletedSubscriber String (Result Http.Error ())
    | ToggleInputRead String String
    | ToggleOutputDraft String String
    | ToggleOutputPublish String String
    | SaveUserPermissions String
    | SavedUserPermissions (Result Http.Error TeamUser)
    | DismissFeedback


init : Model
init =
    { activeTab = SubscribersTab
    , subscribers = RemoteData.NotAsked
    , users = RemoteData.NotAsked
    , inputs = RemoteData.NotAsked
    , outputs = RemoteData.NotAsked
    , showAddSubscriber = False
    , subEmail = ""
    , subName = ""
    , subOutputIds = []
    , savingSub = False
    , editedPerms = Dict.empty
    , savingUserId = Nothing
    , feedback = Nothing
    }


load : Bool -> Model -> ( Model, Cmd Msg )
load isAdmin model =
    ( { model
        | subscribers = RemoteData.Loading
        , outputs = RemoteData.Loading
        , inputs =
            if isAdmin then
                RemoteData.Loading

            else
                model.inputs
        , users =
            if isAdmin then
                RemoteData.Loading

            else
                model.users
      }
    , Cmd.batch
        ([ Api.getSubscribers GotSubscribers
         , Api.getOutputs GotOutputs
         ]
            ++ (if isAdmin then
                    [ Api.getInputs GotInputs
                    , Api.getUsers GotUsers
                    ]

                else
                    []
               )
        )
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        SelectTab tab ->
            ( { model | activeTab = tab, feedback = Nothing }, Cmd.none )

        GotSubscribers res ->
            ( { model | subscribers = RemoteData.fromResult res }, Cmd.none )

        GotUsers res ->
            let
                permsDict =
                    case res of
                        Ok list ->
                            list
                                |> List.map (\u -> ( u.id, u.permissions ))
                                |> Dict.fromList

                        Err _ ->
                            model.editedPerms
            in
            ( { model
                | users = RemoteData.fromResult res
                , editedPerms = permsDict
              }
            , Cmd.none
            )

        GotInputs res ->
            ( { model | inputs = RemoteData.fromResult res }, Cmd.none )

        GotOutputs res ->
            ( { model | outputs = RemoteData.fromResult res }, Cmd.none )

        ToggleAddSubscriber ->
            ( { model | showAddSubscriber = not model.showAddSubscriber, feedback = Nothing }, Cmd.none )

        SetSubEmail v ->
            ( { model | subEmail = v }, Cmd.none )

        SetSubName v ->
            ( { model | subName = v }, Cmd.none )

        ToggleSubOutput oid ->
            ( { model | subOutputIds = Ui.toggleMember oid model.subOutputIds }, Cmd.none )

        SubmitAddSubscriber ->
            ( { model | savingSub = True, feedback = Nothing }
            , Api.createSubscriber
                { email = String.trim model.subEmail
                , name = String.trim model.subName
                , outputIds = model.subOutputIds
                }
                CreatedSubscriber
            )

        CreatedSubscriber (Ok created) ->
            ( { model
                | subscribers = RemoteData.map (\xs -> created :: xs) model.subscribers
                , savingSub = False
                , showAddSubscriber = False
                , subEmail = ""
                , subName = ""
                , subOutputIds = []
                , feedback = Just ( "alert-ok", "Subscriber " ++ created.email ++ " added." )
              }
            , Cmd.none
            )

        CreatedSubscriber (Err err) ->
            ( { model | savingSub = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        DeleteSubscriber id ->
            ( { model | feedback = Nothing }
            , Api.deleteSubscriber id (DeletedSubscriber id)
            )

        DeletedSubscriber id (Ok ()) ->
            ( { model
                | subscribers = RemoteData.map (List.filter (\s -> s.id /= id)) model.subscribers
                , feedback = Just ( "alert-ok", "Subscriber removed." )
              }
            , Cmd.none
            )

        DeletedSubscriber _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        ToggleInputRead userId inputId ->
            ( { model
                | editedPerms =
                    updatePermsDict userId
                        (\p -> { p | inputReadIds = Ui.toggleMember inputId p.inputReadIds })
                        model.editedPerms
              }
            , Cmd.none
            )

        ToggleOutputDraft userId outputId ->
            ( { model
                | editedPerms =
                    updatePermsDict userId
                        (\p -> { p | outputDraftIds = Ui.toggleMember outputId p.outputDraftIds })
                        model.editedPerms
              }
            , Cmd.none
            )

        ToggleOutputPublish userId outputId ->
            ( { model
                | editedPerms =
                    updatePermsDict userId
                        (\p -> { p | outputPublishIds = Ui.toggleMember outputId p.outputPublishIds })
                        model.editedPerms
              }
            , Cmd.none
            )

        SaveUserPermissions userId ->
            let
                perms =
                    Dict.get userId model.editedPerms
                        |> Maybe.withDefault Types.emptyPermissions
            in
            ( { model | savingUserId = Just userId, feedback = Nothing }
            , Api.updateUserPermissions userId perms SavedUserPermissions
            )

        SavedUserPermissions (Ok updated) ->
            ( { model
                | savingUserId = Nothing
                , users =
                    RemoteData.map
                        (List.map
                            (\u ->
                                if u.id == updated.id then
                                    updated

                                else
                                    u
                            )
                        )
                        model.users
                , editedPerms = Dict.insert updated.id updated.permissions model.editedPerms
                , feedback = Just ( "alert-ok", "Updated permissions for " ++ updated.email ++ "." )
              }
            , Cmd.none
            )

        SavedUserPermissions (Err err) ->
            ( { model | savingUserId = Nothing, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


updatePermsDict : String -> (Permissions -> Permissions) -> Dict String Permissions -> Dict String Permissions
updatePermsDict userId fn dict =
    let
        current =
            Dict.get userId dict |> Maybe.withDefault Types.emptyPermissions
    in
    Dict.insert userId (fn current) dict


view : Bootstrap -> Model -> Html Msg
view bootstrap model =
    let
        isAdmin =
            bootstrap.user |> Maybe.map .isAdmin |> Maybe.withDefault False
    in
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "People"
            "Manage newsletter subscribers and editorial team permissions."
            (if model.activeTab == SubscribersTab then
                [ button [ type_ "button", class "btn btn-primary", onClick ToggleAddSubscriber ]
                    [ text
                        (if model.showAddSubscriber then
                            "Cancel"

                         else
                            "Add Subscriber"
                        )
                    ]
                ]

             else
                []
            )
        , div [ class "tabs" ]
            ([ button
                [ type_ "button"
                , class
                    (if model.activeTab == SubscribersTab then
                        "tab is-active"

                     else
                        "tab"
                    )
                , onClick (SelectTab SubscribersTab)
                ]
                [ text "Subscribers" ]
             ]
                ++ (if isAdmin then
                        [ button
                            [ type_ "button"
                            , class
                                (if model.activeTab == TeamTab then
                                    "tab is-active"

                                 else
                                    "tab"
                                )
                            , onClick (SelectTab TeamTab)
                            ]
                            [ text "Team" ]
                        ]

                    else
                        []
                   )
            )
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , case model.activeTab of
            SubscribersTab ->
                viewSubscribers model

            TeamTab ->
                if isAdmin then
                    viewTeam model

                else
                    Ui.errorCard "Administrator privileges are required to manage team permissions."
        ]


viewSubscribers : Model -> Html Msg
viewSubscribers model =
    let
        outputs =
            RemoteData.withDefault [] model.outputs

        outputName oid =
            outputs
                |> List.filter (\o -> o.id == oid)
                |> List.head
                |> Maybe.map .name
                |> Maybe.withDefault oid
    in
    div []
        [ if model.showAddSubscriber then
            div [ class "card", Html.Attributes.style "margin-bottom" "16px" ]
                [ h2 [] [ text "Add Subscriber" ]
                , form [ onSubmit SubmitAddSubscriber ]
                    [ div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label [] [ text "Email" ]
                            , input [ class "input", type_ "email", required True, placeholder "reader@example.com", value model.subEmail, onInput SetSubEmail ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Name (optional)" ]
                            , input [ class "input", type_ "text", placeholder "Alex Reader", value model.subName, onInput SetSubName ] []
                            ]
                        , div [ class "field field-full" ]
                            [ label [] [ text "Subscribed Outputs" ]
                            , if List.isEmpty outputs then
                                p [ class "muted small" ] [ text "No outputs available yet." ]

                              else
                                div [ class "check-group" ]
                                    (List.map
                                        (\o ->
                                            label [ class "check-label" ]
                                                [ input
                                                    [ type_ "checkbox"
                                                    , checked (List.member o.id model.subOutputIds)
                                                    , onCheck (\_ -> ToggleSubOutput o.id)
                                                    ]
                                                    []
                                                , span [] [ text o.name ]
                                                ]
                                        )
                                        outputs
                                    )
                            ]
                        ]
                    , div [ class "form-actions" ]
                        [ button [ type_ "button", class "btn", onClick ToggleAddSubscriber ] [ text "Cancel" ]
                        , button [ type_ "submit", class "btn btn-primary", disabled model.savingSub ]
                            [ text
                                (if model.savingSub then
                                    "Adding…"

                                 else
                                    "Add Subscriber"
                                )
                            ]
                        ]
                    ]
                ]

          else
            text ""
        , case model.subscribers of
            RemoteData.NotAsked ->
                Ui.loadingCard "Loading subscribers…"

            RemoteData.Loading ->
                Ui.loadingCard "Loading subscribers…"

            RemoteData.Failure err ->
                Ui.errorCard (Api.httpErrorToString err)

            RemoteData.Success subs ->
                div [ class "card" ]
                    [ if List.isEmpty subs then
                        Ui.emptyState "No subscribers yet."

                      else
                        div [ class "table-wrap" ]
                            [ table []
                                [ thead []
                                    [ tr []
                                        [ th [] [ text "Email" ]
                                        , th [] [ text "Name" ]
                                        , th [] [ text "Status" ]
                                        , th [] [ text "Outputs" ]
                                        , th [] [ text "Actions" ]
                                        ]
                                    ]
                                , tbody []
                                    (List.map
                                        (\s ->
                                            tr []
                                                [ td [ class "mono small" ] [ text s.email ]
                                                , td [] [ text s.name ]
                                                , td []
                                                    [ Ui.badge
                                                        (if s.status == "confirmed" then
                                                            "badge-ok"

                                                         else
                                                            "badge-warn"
                                                        )
                                                        s.status
                                                    ]
                                                , td []
                                                    [ div [ class "row-actions" ]
                                                        (List.map (\oid -> Ui.badge "" (outputName oid)) s.outputIds)
                                                    ]
                                                , td []
                                                    [ button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteSubscriber s.id) ] [ text "Delete" ] ]
                                                ]
                                        )
                                        subs
                                    )
                                ]
                            ]
                    ]
        ]


viewTeam : Model -> Html Msg
viewTeam model =
    let
        inputs =
            RemoteData.withDefault [] model.inputs

        outputs =
            RemoteData.withDefault [] model.outputs
    in
    case model.users of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading team members…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading team members…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success users ->
            if List.isEmpty users then
                div [ class "card" ] [ Ui.emptyState "No OIDC users have signed in yet." ]

            else
                div [ class "perm-matrix" ] (List.map (viewUserCard model inputs outputs) users)


viewUserCard : Model -> List InputSource -> List OutputChannel -> TeamUser -> Html Msg
viewUserCard model inputs outputs user =
    let
        perms =
            Dict.get user.id model.editedPerms
                |> Maybe.withDefault user.permissions

        isSaving =
            model.savingUserId == Just user.id
    in
    div [ class "card" ]
        [ div [ class "card-header" ]
            [ div []
                [ h3 []
                    [ text
                        (if String.isEmpty user.name then
                            user.email

                         else
                            user.name
                        )
                    ]
                , p [ class "muted small mono" ] [ text user.email ]
                ]
            , div [ class "row-actions" ]
                [ if user.isAdmin then
                    Ui.permBadge "admin"

                  else
                    button
                        [ type_ "button"
                        , class "btn btn-sm btn-primary"
                        , disabled isSaving
                        , onClick (SaveUserPermissions user.id)
                        ]
                        [ text
                            (if isSaving then
                                "Saving…"

                             else
                                "Save Permissions"
                            )
                        ]
                ]
            ]
        , if user.isAdmin then
            p [ class "muted small" ] [ text "Administrators automatically have read, draft, and publish access to all inputs and outputs." ]

          else
            div [ class "grid-2" ]
                [ div [ class "perm-matrix" ]
                    [ h3 [] [ text "Inputs ", Ui.permBadge "read" ]
                    , if List.isEmpty inputs then
                        p [ class "muted small" ] [ text "No inputs configured." ]

                      else
                        div [ class "perm-matrix" ]
                            (List.map
                                (\inp ->
                                    div [ class "perm-row" ]
                                        [ span []
                                            [ text
                                                (if String.isEmpty inp.name then
                                                    inp.repo

                                                 else
                                                    inp.name
                                                )
                                            ]
                                        , label [ class "check-label" ]
                                            [ input
                                                [ type_ "checkbox"
                                                , checked (List.member inp.id perms.inputReadIds)
                                                , onCheck (\_ -> ToggleInputRead user.id inp.id)
                                                ]
                                                []
                                            , Ui.permBadge "read"
                                            ]
                                        ]
                                )
                                inputs
                            )
                    ]
                , div [ class "perm-matrix" ]
                    [ h3 [] [ text "Outputs ", Ui.permBadge "draft", text " ", Ui.permBadge "publish" ]
                    , if List.isEmpty outputs then
                        p [ class "muted small" ] [ text "No outputs configured." ]

                      else
                        div [ class "perm-matrix" ]
                            (List.map
                                (\out ->
                                    div [ class "perm-row" ]
                                        [ span [] [ text out.name ]
                                        , div [ class "check-group" ]
                                            [ label [ class "check-label" ]
                                                [ input
                                                    [ type_ "checkbox"
                                                    , checked (List.member out.id perms.outputDraftIds)
                                                    , onCheck (\_ -> ToggleOutputDraft user.id out.id)
                                                    ]
                                                    []
                                                , Ui.permBadge "draft"
                                                ]
                                            , label [ class "check-label" ]
                                                [ input
                                                    [ type_ "checkbox"
                                                    , checked (List.member out.id perms.outputPublishIds)
                                                    , onCheck (\_ -> ToggleOutputPublish user.id out.id)
                                                    ]
                                                    []
                                                , Ui.permBadge "publish"
                                                ]
                                            ]
                                        ]
                                )
                                outputs
                            )
                    ]
                ]
        ]
