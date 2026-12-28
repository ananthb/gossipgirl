module Page.People exposing (Model, Msg, Tab(..), init, load, loadSubscribers, loadTeam, update, view, viewSubscribersPage, viewTeamPage)

{-| People directory: Subscribers tab and admin-only Team permissions tab.
-}

import Api
import Dict exposing (Dict)
import Html exposing (Html, button, div, form, h2, h3, input, label, option, p, select, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (checked, class, disabled, placeholder, required, selected, type_, value)
import Html.Events exposing (onCheck, onClick, onInput, onSubmit)
import Http
import RemoteData exposing (WebData)
import Types exposing (Bootstrap, InputSource, OutputChannel, Permissions, Subscriber, TeamUser)
import Ui


type Tab
    = SubscribersTab
    | TeamTab


type alias Model =
    { orgId : String
    , activeTab : Tab
    , subscribers : WebData (List Subscriber)
    , listFilter : String
    , users : WebData (List TeamUser)
    , inputs : WebData (List InputSource)
    , outputs : WebData (List OutputChannel)
    , showAddSubscriber : Bool
    , subEmail : String
    , subWhatsapp : String
    , subName : String
    , subOutputIds : List String
    , savingSub : Bool
    , editedPerms : Dict String Permissions
    , savingUserId : Maybe String
    , feedback : Maybe ( String, String )
    }


type Msg
    = SelectTab Tab
    | FilterList String
    | GotSubscribers String (Result Http.Error (List Subscriber))
    | GotUsers (Result Http.Error (List TeamUser))
    | GotInputs (Result Http.Error (List InputSource))
    | GotOutputs (Result Http.Error (List OutputChannel))
    | ToggleAddSubscriber
    | SetSubEmail String
    | SetSubWhatsapp String
    | SetSubName String
    | ToggleSubOutput String
    | SubmitAddSubscriber
    | CreatedSubscriber (Result Http.Error Subscriber)
    | Unsubscribe String String
    | Unsubscribed (Result Http.Error ())
    | DeleteSubscriber String
    | DeletedSubscriber String (Result Http.Error ())
    | ToggleInputRead String String
    | ToggleOutputDraft String String
    | ToggleOutputPublish String String
    | ToggleSubscribers String String
    | SaveUserPermissions String
    | SavedUserPermissions String (Result Http.Error Permissions)
    | DismissFeedback


init : Model
init =
    { orgId = ""
    , activeTab = SubscribersTab
    , subscribers = RemoteData.NotAsked
    , listFilter = ""
    , users = RemoteData.NotAsked
    , inputs = RemoteData.NotAsked
    , outputs = RemoteData.NotAsked
    , showAddSubscriber = False
    , subEmail = ""
    , subWhatsapp = ""
    , subName = ""
    , subOutputIds = []
    , savingSub = False
    , editedPerms = Dict.empty
    , savingUserId = Nothing
    , feedback = Nothing
    }


loadSubscribers : String -> Model -> ( Model, Cmd Msg )
loadSubscribers orgId model =
    let
        nextFilter =
            if model.orgId /= orgId then
                ""

            else
                model.listFilter
    in
    ( { model
        | orgId = orgId
        , activeTab = SubscribersTab
        , listFilter = nextFilter
        , subscribers = RemoteData.Loading
        , outputs = RemoteData.Loading
      }
    , Cmd.batch
        [ Api.getSubscribers orgId nextFilter (GotSubscribers nextFilter)
        , Api.getOutputs orgId GotOutputs
        ]
    )


loadTeam : Bool -> String -> Model -> ( Model, Cmd Msg )
loadTeam isAdmin orgId model =
    if isAdmin then
        ( { model
            | orgId = orgId
            , activeTab = TeamTab
            , users = RemoteData.Loading
            , inputs = RemoteData.Loading
            , outputs = RemoteData.Loading
          }
        , Cmd.batch
            [ Api.getUsers GotUsers
            , Api.getInputs orgId GotInputs
            , Api.getOutputs orgId GotOutputs
            ]
        )

    else
        ( { model | orgId = orgId, activeTab = TeamTab }, Cmd.none )


load : Bool -> String -> Model -> ( Model, Cmd Msg )
load isAdmin orgId model =
    let
        nextFilter =
            if model.orgId /= orgId then
                ""

            else
                model.listFilter
    in
    ( { model
        | orgId = orgId
        , listFilter = nextFilter
        , subscribers = RemoteData.Loading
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
        ([ Api.getSubscribers orgId nextFilter (GotSubscribers nextFilter)
         , Api.getOutputs orgId GotOutputs
         ]
            ++ (if isAdmin then
                    [ Api.getInputs orgId GotInputs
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

        FilterList outputId ->
            ( { model | listFilter = outputId, subscribers = RemoteData.Loading }
            , Api.getSubscribers model.orgId outputId (GotSubscribers outputId)
            )

        GotSubscribers outputId res ->
            if outputId == model.listFilter then
                ( { model | subscribers = RemoteData.fromResult res }, Cmd.none )

            else
                ( model, Cmd.none )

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

        SetSubWhatsapp v ->
            ( { model | subWhatsapp = v }, Cmd.none )

        SetSubName v ->
            ( { model | subName = v }, Cmd.none )

        ToggleSubOutput oid ->
            ( { model | subOutputIds = Ui.toggleMember oid model.subOutputIds }, Cmd.none )

        SubmitAddSubscriber ->
            ( { model | savingSub = True, feedback = Nothing }
            , Api.createSubscriber
                { orgId = model.orgId
                , email = String.trim model.subEmail
                , whatsapp = String.trim model.subWhatsapp
                , name = String.trim model.subName
                , outputIds = model.subOutputIds
                }
                CreatedSubscriber
            )

        CreatedSubscriber (Ok created) ->
            let
                labelText =
                    if not (String.isEmpty created.email) then
                        created.email

                    else
                        created.whatsapp
            in
            ( { model
                | subscribers = RemoteData.Loading
                , savingSub = False
                , showAddSubscriber = False
                , subEmail = ""
                , subWhatsapp = ""
                , subName = ""
                , subOutputIds = []
                , feedback = Just ( "alert-ok", "Saved " ++ labelText ++ "." )
              }
            , Api.getSubscribers model.orgId model.listFilter (GotSubscribers model.listFilter)
            )

        CreatedSubscriber (Err err) ->
            ( { model | savingSub = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        Unsubscribe subscriberId outputId ->
            ( { model | feedback = Nothing }
            , Api.unsubscribe subscriberId outputId Unsubscribed
            )

        Unsubscribed (Ok ()) ->
            ( { model | feedback = Just ( "alert-ok", "Subscriber removed from the subscriber list." ) }
            , Api.getSubscribers model.orgId model.listFilter (GotSubscribers model.listFilter)
            )

        Unsubscribed (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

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

        ToggleSubscribers userId outputId ->
            ( { model
                | editedPerms =
                    updatePermsDict userId
                        (\p -> { p | subscriberManageIds = Ui.toggleMember outputId p.subscriberManageIds })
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
            , Api.updateUserPermissions userId perms (SavedUserPermissions userId)
            )

        SavedUserPermissions userId (Ok permissions) ->
            ( { model
                | savingUserId = Nothing
                , users =
                    RemoteData.map
                        (List.map
                            (\u ->
                                if u.id == userId then
                                    { u | permissions = permissions }

                                else
                                    u
                            )
                        )
                        model.users
                , editedPerms = Dict.insert userId permissions model.editedPerms
                , feedback = Just ( "alert-ok", "Permissions saved." )
              }
            , Cmd.none
            )

        SavedUserPermissions _ (Err err) ->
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


viewSubscribersPage : Bootstrap -> Model -> Html Msg
viewSubscribersPage bootstrap model =
    let
        isAdmin =
            bootstrap.user |> Maybe.map .isAdmin |> Maybe.withDefault False

        lists =
            RemoteData.withDefault [] model.outputs
                |> List.filter (\o -> isAdmin || List.member o.id bootstrap.permissions.subscriberManageIds)
    in
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "Subscribers"
            "People subscribed to your subscriber lists."
            (if not (List.isEmpty lists) then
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
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if isAdmin || not (List.isEmpty bootstrap.permissions.subscriberManageIds) then
            viewSubscribers isAdmin bootstrap.whatsappEnabled lists model

          else
            Ui.emptyState "You need subscriber access to a subscriber list."
        ]


viewTeamPage : Bootstrap -> Model -> Html Msg
viewTeamPage bootstrap model =
    let
        isAdmin =
            bootstrap.user |> Maybe.map .isAdmin |> Maybe.withDefault False
    in
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "Team"
            "Manage team members and their per-feed and per-list permissions."
            []
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if isAdmin then
            viewTeam model

          else
            Ui.errorCard "Administrator privileges are required to manage team permissions."
        ]


view : Bootstrap -> Model -> Html Msg
view bootstrap model =
    let
        isAdmin =
            bootstrap.user |> Maybe.map .isAdmin |> Maybe.withDefault False

        lists =
            RemoteData.withDefault [] model.outputs
                |> List.filter (\o -> isAdmin || List.member o.id bootstrap.permissions.subscriberManageIds)
    in
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "People"
            "Manage subscribers and team permissions."
            (if model.activeTab == SubscribersTab && not (List.isEmpty lists) then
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
                    (if model.activeTab == SubscribersTab && not (List.isEmpty lists) then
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
                if isAdmin || not (List.isEmpty bootstrap.permissions.subscriberManageIds) then
                    viewSubscribers isAdmin bootstrap.whatsappEnabled lists model

                else
                    Ui.emptyState "You need subscriber access to a subscriber list."

            TeamTab ->
                if isAdmin then
                    viewTeam model

                else
                    Ui.errorCard "Administrator privileges are required to manage team permissions."
        ]


viewSubscribers : Bool -> Bool -> List OutputChannel -> Model -> Html Msg
viewSubscribers isAdmin whatsappEnabled outputs model =
    let

        outputName oid =
            outputs
                |> List.filter (\o -> o.id == oid)
                |> List.head
                |> Maybe.map .name
                |> Maybe.withDefault oid
    in
    div []
        [ div [ class "field" ]
            [ label []
                [ text "Subscriber list"
                , select [ class "select", onInput FilterList ]
                    (option [ value "", selected (model.listFilter == "") ] [ text "All subscriber lists" ]
                        :: List.map (\o -> option [ value o.id, selected (model.listFilter == o.id) ] [ text o.name ]) outputs
                    )
                ]
            ]
        , if model.showAddSubscriber then
            div [ class "card", Html.Attributes.style "margin-bottom" "16px" ]
                [ h2 [] [ text "Add Subscriber" ]
                , form [ onSubmit SubmitAddSubscriber ]
                    [ div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label []
                                [ text
                                    (if whatsappEnabled then
                                        "Email (optional if WhatsApp set)"

                                     else
                                        "Email"
                                    )
                                ]
                            , input [ class "input", type_ "email", required (not whatsappEnabled), placeholder "reader@example.com", value model.subEmail, onInput SetSubEmail ] []
                            ]
                        , if whatsappEnabled then
                            div [ class "field" ]
                                [ label [] [ text "WhatsApp (optional, E.164)" ]
                                , input [ class "input", type_ "tel", placeholder "+919876543210", value model.subWhatsapp, onInput SetSubWhatsapp ] []
                                ]

                          else
                            text ""
                        , div [ class "field" ]
                            [ label [] [ text "Name (optional)" ]
                            , input [ class "input", type_ "text", placeholder "Alex Reader", value model.subName, onInput SetSubName ] []
                            ]
                        , div [ class "field field-full" ]
                            [ label [] [ text "Subscriber Lists" ]
                            , if List.isEmpty outputs then
                                p [ class "muted small" ] [ text "No subscriber lists yet." ]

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
                        , button
                            [ type_ "submit"
                            , class "btn btn-primary"
                            , disabled
                                (model.savingSub
                                    || List.isEmpty model.subOutputIds
                                    || (String.isEmpty (String.trim model.subEmail) && String.isEmpty (String.trim model.subWhatsapp))
                                )
                            ]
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
                                        [ th [] [ text "Contact" ]
                                        , th [] [ text "Name" ]
                                        , th [] [ text "Status" ]
                                        , th [] [ text "Subscriber Lists" ]
                                        , th [] [ text "Actions" ]
                                        ]
                                    ]
                                , tbody []
                                    (List.map
                                        (\s ->
                                            tr []
                                                [ td [ class "mono small" ]
                                                    [ if not (String.isEmpty s.email) then
                                                        div [] [ text s.email ]

                                                      else
                                                        text ""
                                                    , if not (String.isEmpty s.whatsapp) then
                                                        div [ class "muted" ] [ text ("WA: " ++ s.whatsapp) ]

                                                      else
                                                        text ""
                                                    ]
                                                , td [] [ text s.name ]
                                                , td []
                                                    [ Ui.badge
                                                        (if s.status == "enabled" then
                                                            "badge-ok"

                                                         else
                                                            "badge-warn"
                                                        )
                                                        s.status
                                                    ]
                                                , td []
                                                    [ div [ class "list-chips" ]
                                                        (List.map
                                                            (\sub ->
                                                                let
                                                                    isUnsub =
                                                                        sub.status == "unsubscribed"

                                                                    chipLabel =
                                                                        if sub.status == "confirmed" then
                                                                            outputName sub.outputId

                                                                        else
                                                                            outputName sub.outputId ++ " · " ++ sub.status
                                                                in
                                                                span
                                                                    [ class
                                                                        (if isUnsub then
                                                                            "list-chip list-chip-muted"

                                                                         else
                                                                            "list-chip"
                                                                        )
                                                                    ]
                                                                    [ span [] [ text chipLabel ]
                                                                    , if isUnsub then
                                                                        text ""

                                                                      else
                                                                        button
                                                                            [ type_ "button"
                                                                            , class "list-chip-remove"
                                                                            , Html.Attributes.title ("Unsubscribe from " ++ outputName sub.outputId)
                                                                            , onClick (Unsubscribe s.id sub.outputId)
                                                                            ]
                                                                            [ text "×" ]
                                                                    ]
                                                            )
                                                            s.subscriptions
                                                        )
                                                    ]
                                                , td []
                                                    [ div [ class "row-actions" ]
                                                        (if isAdmin then
                                                            [ button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteSubscriber s.id) ] [ text "Delete" ] ]

                                                         else
                                                            []
                                                        )
                                                    ]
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
            p [ class "muted small" ] [ text "Administrators can manage all feeds, campaigns and subscribers." ]

          else
            div [ class "grid-2" ]
                [ div [ class "perm-matrix" ]
                    [ h3 [] [ text "Feeds ", Ui.permBadge "read" ]
                    , if List.isEmpty inputs then
                        p [ class "muted small" ] [ text "No feeds yet." ]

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
                    [ h3 [] [ text "Subscriber Lists" ]
                    , if List.isEmpty outputs then
                        p [ class "muted small" ] [ text "No subscriber lists yet." ]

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
                                                    , checked (List.member out.id perms.subscriberManageIds)
                                                    , onCheck (\_ -> ToggleSubscribers user.id out.id)
                                                    ]
                                                    []
                                                , text "Manage subscribers"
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
