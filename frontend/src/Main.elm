module Main exposing (main)

{-| GossipGirl admin SPA entry point.
-}

import Api
import Browser
import Browser.Navigation as Nav
import Html exposing (Html, a, aside, button, div, h1, header, main_, nav, option, p, select, span, text)
import Html.Attributes exposing (class, disabled, href, selected, type_, value)
import Html.Events exposing (onClick, onInput)
import Html.Keyed as Keyed
import Http
import Page.Account
import Page.Content
import Page.Dashboard
import Page.Digests
import Page.Inputs
import Page.Issues
import Page.Outputs
import Page.People
import RemoteData exposing (WebData)
import Route exposing (Route)
import Types exposing (Bootstrap)
import Ui
import Url exposing (Url)


type alias Flags =
    { origin : String }


type alias Model =
    { key : Nav.Key
    , origin : String
    , route : Route
    , drawerOpen : Bool
    , bootstrap : WebData Bootstrap
    , authBusy : Bool
    , authError : Maybe String
    , inputsPage : Page.Inputs.Model
    , outputsPage : Page.Outputs.Model
    , issuesPage : Page.Issues.Model
    , digestsPage : Page.Digests.Model
    , peoplePage : Page.People.Model
    , accountPage : Page.Account.Model
    , activeOrgId : String
    , orgTransitioning : Bool
    }


type Msg
    = LinkClicked Browser.UrlRequest
    | UrlChanged Url
    | GotBootstrap (Result Http.Error Bootstrap)
    | ToggleDrawer
    | CloseDrawer
    | DevLogin
    | DevLoggedIn (Result Http.Error ())
    | Logout
    | LoggedOut (Result Http.Error ())
    | InputsMsg Page.Inputs.Msg
    | OutputsMsg Page.Outputs.Msg
    | IssuesMsg Page.Issues.Msg
    | DigestsMsg Page.Digests.Msg
    | PeopleMsg Page.People.Msg
    | AccountMsg Page.Account.Msg
    | SelectOrg String


main : Program Flags Model Msg
main =
    Browser.application
        { init = init
        , view = view
        , update = update
        , subscriptions = \_ -> Sub.none
        , onUrlChange = UrlChanged
        , onUrlRequest = LinkClicked
        }


init : Flags -> Url -> Nav.Key -> ( Model, Cmd Msg )
init flags url key =
    ( { key = key
      , origin = flags.origin
      , route = Route.fromUrl url
      , drawerOpen = False
      , bootstrap = RemoteData.Loading
      , authBusy = False
      , authError = Nothing
      , inputsPage = Page.Inputs.init
      , outputsPage = Page.Outputs.init
      , issuesPage = Page.Issues.init
      , digestsPage = Page.Digests.init
      , peoplePage = Page.People.init
      , accountPage = Page.Account.init
      , activeOrgId = ""
      , orgTransitioning = False
      }
    , Api.getBootstrap "" GotBootstrap
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        LinkClicked urlRequest ->
            case urlRequest of
                Browser.Internal url ->
                    if String.startsWith "/auth/" url.path then
                        ( model, Nav.load (Url.toString url) )

                    else
                        ( { model | drawerOpen = False }
                        , Nav.pushUrl model.key (Url.toString url)
                        )

                Browser.External urlStr ->
                    ( model, Nav.load urlStr )

        UrlChanged url ->
            let
                nextRoute =
                    Route.fromUrl url

                nextModel =
                    { model | route = nextRoute, drawerOpen = False }
            in
            case model.bootstrap of
                RemoteData.Success bs ->
                    if bs.authenticated then
                        loadForRoute bs model.activeOrgId nextRoute nextModel

                    else
                        ( nextModel, Cmd.none )

                _ ->
                    ( nextModel, Cmd.none )

        GotBootstrap result ->
            case result of
                Ok bs ->
                    let
                        resolvedOrgId =
                            if not (String.isEmpty model.activeOrgId) && List.any (\o -> o.id == model.activeOrgId) bs.orgs then
                                model.activeOrgId

                            else
                                bs.orgs |> List.head |> Maybe.map .id |> Maybe.withDefault ""

                        updated =
                            { model
                                | bootstrap = RemoteData.Success bs
                                , authBusy = False
                                , authError = Nothing
                                , activeOrgId = resolvedOrgId
                                , orgTransitioning = False
                            }
                    in
                    if bs.authenticated then
                        if resolvedOrgId /= model.activeOrgId && not (String.isEmpty resolvedOrgId) then
                            ( updated, Api.getBootstrap resolvedOrgId GotBootstrap )

                        else
                            loadForRoute bs resolvedOrgId updated.route updated

                    else
                        ( { updated | activeOrgId = "" }, Cmd.none )

                Err err ->
                    ( { model
                        | bootstrap = RemoteData.Failure err
                        , authBusy = False
                        , orgTransitioning = False
                      }
                    , Cmd.none
                    )

        ToggleDrawer ->
            ( { model | drawerOpen = not model.drawerOpen }, Cmd.none )

        CloseDrawer ->
            ( { model | drawerOpen = False }, Cmd.none )

        DevLogin ->
            ( { model | authBusy = True, authError = Nothing }
            , Api.devLogin DevLoggedIn
            )

        DevLoggedIn (Ok ()) ->
            ( { model | bootstrap = RemoteData.Loading, activeOrgId = "" }
            , Api.getBootstrap "" GotBootstrap
            )

        DevLoggedIn (Err err) ->
            ( { model | authBusy = False, authError = Just (Api.httpErrorToString err) }
            , Cmd.none
            )

        Logout ->
            ( { model | authBusy = True }
            , Api.logout LoggedOut
            )

        LoggedOut _ ->
            ( { model
                | authBusy = False
                , bootstrap = RemoteData.Loading
                , activeOrgId = ""
                , orgTransitioning = False
                , inputsPage = Page.Inputs.init
                , outputsPage = Page.Outputs.init
                , issuesPage = Page.Issues.init
                , digestsPage = Page.Digests.init
                , peoplePage = Page.People.init
              }
            , Api.getBootstrap "" GotBootstrap
            )

        InputsMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Inputs.update subMsg model.inputsPage
            in
            ( { model | inputsPage = subModel }, Cmd.map InputsMsg subCmd )

        OutputsMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Outputs.update subMsg model.outputsPage
            in
            ( { model | outputsPage = subModel }, Cmd.map OutputsMsg subCmd )

        IssuesMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Issues.update subMsg model.issuesPage
            in
            ( { model | issuesPage = subModel }, Cmd.map IssuesMsg subCmd )

        DigestsMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Digests.update subMsg model.digestsPage
            in
            ( { model | digestsPage = subModel }, Cmd.map DigestsMsg subCmd )

        PeopleMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.People.update subMsg model.peoplePage
            in
            ( { model | peoplePage = subModel }, Cmd.map PeopleMsg subCmd )

        AccountMsg subMsg ->
            let
                ( subModel, subCmd, outMsg ) =
                    Page.Account.update subMsg model.accountPage

                nextModel =
                    { model | accountPage = subModel }
            in
            case outMsg of
                Page.Account.NoOut ->
                    ( nextModel, Cmd.map AccountMsg subCmd )

                Page.Account.SelectOrg newOrgId ->
                    let
                        ( switchedModel, switchedCmd ) =
                            switchOrg newOrgId nextModel
                    in
                    ( switchedModel, Cmd.batch [ Cmd.map AccountMsg subCmd, switchedCmd ] )

                Page.Account.RefreshBootstrap ->
                    ( nextModel, Cmd.batch [ Cmd.map AccountMsg subCmd, Api.getBootstrap nextModel.activeOrgId GotBootstrap ] )

        SelectOrg newOrgId ->
            switchOrg newOrgId model


switchOrg : String -> Model -> ( Model, Cmd Msg )
switchOrg newOrgId model =
    if newOrgId == model.activeOrgId then
        ( model, Cmd.none )

    else
        ( { model
            | activeOrgId = newOrgId
            , orgTransitioning = True
            , inputsPage = Page.Inputs.init
            , outputsPage = Page.Outputs.init
            , issuesPage = Page.Issues.init
            , digestsPage = Page.Digests.init
            , peoplePage = Page.People.init
          }
        , Api.getBootstrap newOrgId GotBootstrap
        )


loadForRoute : Bootstrap -> String -> Route -> Model -> ( Model, Cmd Msg )
loadForRoute bs orgId route model =
    let
        isAdmin =
            bs.user |> Maybe.map .isAdmin |> Maybe.withDefault False
    in
    case route of
        Route.Dashboard ->
            let
                ( issuesModel, issuesCmd ) =
                    Page.Issues.load orgId model.issuesPage

                ( digestsModel, digestsCmd ) =
                    Page.Digests.load orgId model.digestsPage
            in
            ( { model | issuesPage = issuesModel, digestsPage = digestsModel }
            , Cmd.batch
                [ Cmd.map IssuesMsg issuesCmd
                , Cmd.map DigestsMsg digestsCmd
                ]
            )

        Route.Content ->
            let
                ( inputsModel, inputsCmd ) =
                    Page.Inputs.load orgId model.inputsPage

                ( issuesModel, issuesCmd ) =
                    Page.Issues.load orgId model.issuesPage

                ( digestsModel, digestsCmd ) =
                    Page.Digests.load orgId model.digestsPage
            in
            ( { model
                | inputsPage = inputsModel
                , issuesPage = issuesModel
                , digestsPage = digestsModel
              }
            , Cmd.batch
                [ Cmd.map InputsMsg inputsCmd
                , Cmd.map IssuesMsg issuesCmd
                , Cmd.map DigestsMsg digestsCmd
                ]
            )

        Route.Inputs ->
            let
                ( subModel, subCmd ) =
                    Page.Inputs.load orgId model.inputsPage
            in
            ( { model | inputsPage = subModel }, Cmd.map InputsMsg subCmd )

        Route.Issues ->
            let
                ( subModel, subCmd ) =
                    Page.Issues.load orgId model.issuesPage
            in
            ( { model | issuesPage = subModel }, Cmd.map IssuesMsg subCmd )

        Route.Digests ->
            let
                ( subModel, subCmd ) =
                    Page.Digests.load orgId model.digestsPage
            in
            ( { model | digestsPage = subModel }, Cmd.map DigestsMsg subCmd )

        Route.Subscribers ->
            let
                ( subModel, subCmd ) =
                    Page.Outputs.load orgId model.outputsPage
            in
            ( { model | outputsPage = subModel }, Cmd.map OutputsMsg subCmd )

        Route.Team ->
            let
                ( subModel, subCmd ) =
                    Page.People.loadTeam isAdmin orgId model.peoplePage
            in
            ( { model | peoplePage = subModel }, Cmd.map PeopleMsg subCmd )

        Route.Account ->
            ( model, Cmd.none )

        Route.NotFound ->
            ( model, Cmd.none )



-- VIEW


view : Model -> Browser.Document Msg
view model =
    let
        appName =
            case model.bootstrap of
                RemoteData.Success bs ->
                    bs.appName

                _ ->
                    "GossipGirl"
    in
    { title = Route.title model.route ++ " · " ++ appName
    , body =
        [ case model.bootstrap of
            RemoteData.NotAsked ->
                div [ class "centered-loader" ] [ text "Loading GossipGirl…" ]

            RemoteData.Loading ->
                div [ class "centered-loader" ] [ text "Loading GossipGirl…" ]

            RemoteData.Failure err ->
                div [ class "auth-screen" ]
                    [ div [ class "auth-card" ]
                        [ div [ class "auth-masthead" ]
                            [ h1 [] [ text "GossipGirl" ]
                            , p [ class "muted" ] [ text "Unable to reach the server." ]
                            ]
                        , Ui.errorCard (Api.httpErrorToString err)
                        , button [ type_ "button", class "btn btn-primary btn-block", onClick (LoggedOut (Ok ())) ]
                            [ text "Retry" ]
                        ]
                    ]

            RemoteData.Success bs ->
                if bs.authenticated then
                    viewShell bs model

                else
                    viewSignIn bs model
        ]
    }


viewSignIn : Bootstrap -> Model -> Html Msg
viewSignIn bs model =
    let
        loginHref =
            if String.isEmpty bs.loginUrl then
                "/auth/login"

            else
                bs.loginUrl
    in
    div [ class "auth-screen" ]
        [ div [ class "auth-card" ]
            [ div [ class "auth-masthead" ]
                [ h1 [] [ text bs.appName ]
                , p [ class "muted" ] [ text "Send newsletters automatically from your content feeds." ]
                ]
            , case model.authError of
                Just errMsg ->
                    Ui.errorCard errMsg

                Nothing ->
                    text ""
            , div [ class "auth-actions" ]
                [ a [ href loginHref, class "btn btn-primary btn-block" ]
                    [ text "Sign in with OIDC" ]
                , if bs.devMode then
                    button
                        [ type_ "button"
                        , class "btn btn-block"
                        , disabled model.authBusy
                        , onClick DevLogin
                        ]
                        [ text
                            (if model.authBusy then
                                "Signing in…"

                             else
                                "Continue with Dev Login"
                            )
                        ]

                  else
                    text ""
                ]
            , if not (String.isEmpty bs.supportEmail) || not (String.isEmpty bs.operatorName) then
                div [ class "muted small", Html.Attributes.style "text-align" "center", Html.Attributes.style "display" "flex", Html.Attributes.style "flex-direction" "column", Html.Attributes.style "gap" "4px" ]
                    [ if not (String.isEmpty bs.supportEmail) then
                        p []
                            [ text "Email support available at "
                            , a [ href ("mailto:" ++ bs.supportEmail) ] [ text bs.supportEmail ]
                            , text "."
                            ]

                      else
                        text ""
                    , viewOperatorCredit bs
                    ]

              else
                text ""
            ]
        ]


viewShell : Bootstrap -> Model -> Html Msg
viewShell bs model =
    div [ class "app-shell" ]
        [ if model.drawerOpen then
            div [ class "drawer-backdrop", onClick CloseDrawer ] []

          else
            text ""
        , aside
            [ class
                (if model.drawerOpen then
                    "sidebar is-open"

                 else
                    "sidebar"
                )
            ]
            [ div [ class "brand" ]
                [ a [ Route.href Route.Dashboard, class "brand-name" ] [ text bs.appName ]
                ]
            , nav [ class "nav-list" ]
                ([ navLink (model.route == Route.Dashboard) Route.Dashboard "Dashboard"
                 , navLink (Route.isContentRoute model.route) Route.Content "Content"
                 , navLink (model.route == Route.Subscribers) Route.Subscribers "Subscribers"
                 ]
                    ++ (if bs.user |> Maybe.map .isAdmin |> Maybe.withDefault False then
                            [ navLink (model.route == Route.Team) Route.Team "Team" ]

                        else
                            []
                       )
                    ++ [ navLink (model.route == Route.Account) Route.Account "Account & Billing" ]
                )
            , div [ class "sidebar-footer" ]
                [ case bs.user of
                    Just u ->
                        let
                            trimmedName =
                                String.trim u.name

                            trimmedEmail =
                                String.trim u.email

                            hasDistinctName =
                                not (String.isEmpty trimmedName)
                                    && (String.toLower trimmedName /= String.toLower trimmedEmail)
                        in
                        div [ class "user-chip" ]
                            [ span [ class "user-chip-name" ]
                                [ text
                                    (if hasDistinctName then
                                        trimmedName

                                     else
                                        trimmedEmail
                                    )
                                ]
                            , if hasDistinctName then
                                span [ class "user-chip-email" ] [ text trimmedEmail ]

                              else
                                text ""
                            , if u.isAdmin then
                                div [] [ Ui.permBadge "admin" ]

                              else
                                text ""
                            ]

                    Nothing ->
                        text ""
                , div [ class "sidebar-actions" ]
                    [ button [ type_ "button", class "btn btn-sm", disabled model.authBusy, onClick Logout ]
                        [ text "Sign out" ]
                    ]
                , if not (String.isEmpty bs.supportEmail) then
                    p [ class "muted small", Html.Attributes.style "padding" "0 6px" ]
                        [ text "Email support: "
                        , a [ href ("mailto:" ++ bs.supportEmail) ] [ text bs.supportEmail ]
                        ]

                  else
                    text ""
                , if not (String.isEmpty bs.operatorName) then
                    div [ class "muted small", Html.Attributes.style "padding" "0 6px" ]
                        [ viewOperatorCredit bs ]

                  else
                    text ""
                ]
            ]
        , div [ class "workspace" ]
            [ viewOrgBar bs model
            , main_ []
                [ Keyed.node "div"
                    [ class
                        (if model.orgTransitioning then
                            "org-stage is-switching"

                         else
                            "org-stage"
                        )
                    ]
                    [ ( model.activeOrgId
                      , div [ class "org-stage-enter" ] [ viewActivePage bs model ]
                      )
                    ]
                ]
            ]
        ]


viewOrgBar : Bootstrap -> Model -> Html Msg
viewOrgBar bs model =
    let
        activeOrg =
            bs.orgs
                |> List.filter (\o -> o.id == model.activeOrgId)
                |> List.head
    in
    header [ class "org-bar" ]
        [ div [ class "org-bar-mobile-left" ]
            [ button [ type_ "button", class "btn btn-sm", onClick ToggleDrawer ] [ text "Menu" ]
            , a
                [ Route.href Route.Dashboard
                , class
                    (if model.drawerOpen then
                        "brand-name mobile-brand is-hidden"

                     else
                        "brand-name mobile-brand"
                    )
                ]
                [ text bs.appName ]
            ]
        , div [ class "org-switcher" ]
            [ span [ class "org-bar-label" ] [ text "Org" ]
            , if List.length bs.orgs > 1 then
                select [ class "select org-bar-select", onInput SelectOrg ]
                    (List.map
                        (\o ->
                            option [ value o.id, selected (o.id == model.activeOrgId) ] [ text o.name ]
                        )
                        bs.orgs
                    )

              else
                span [ class "org-bar-name" ]
                    [ text (activeOrg |> Maybe.map .name |> Maybe.withDefault "No org") ]
            ]
        ]


viewOperatorCredit : Bootstrap -> Html msg
viewOperatorCredit bs =
    if String.isEmpty bs.operatorName then
        text ""

    else if String.isEmpty bs.operatorUrl then
        p [] [ text ("Brought to you by " ++ bs.operatorName ++ ".") ]

    else
        p []
            [ text "Brought to you by "
            , a [ href bs.operatorUrl ] [ text bs.operatorName ]
            , text "."
            ]


navLink : Bool -> Route -> String -> Html Msg
navLink isActive target labelText =
    a
        [ Route.href target
        , class
            (if isActive then
                "nav-link is-active"

             else
                "nav-link"
            )
        ]
        [ span [] [ text labelText ] ]


viewActivePage : Bootstrap -> Model -> Html Msg
viewActivePage bs model =
    case model.route of
        Route.Dashboard ->
            Page.Dashboard.view bs model.issuesPage.issues model.digestsPage.digests

        Route.Content ->
            Page.Content.view bs model.inputsPage.inputs model.issuesPage.issues model.digestsPage.digests

        Route.Inputs ->
            Html.map InputsMsg (Page.Inputs.view bs model.inputsPage)

        Route.Issues ->
            Html.map IssuesMsg (Page.Issues.view model.origin bs model.issuesPage)

        Route.Digests ->
            Html.map DigestsMsg (Page.Digests.view bs model.digestsPage)

        Route.Subscribers ->
            Html.map OutputsMsg (Page.Outputs.view model.origin bs model.outputsPage)

        Route.Team ->
            Html.map PeopleMsg (Page.People.viewTeamPage bs model.peoplePage)

        Route.Account ->
            Html.map AccountMsg (Page.Account.view bs model.activeOrgId model.accountPage)

        Route.NotFound ->
            div [ class "page-wrap" ]
                [ Ui.pageHeader "Page Not Found" "This page does not exist." []
                , div [ class "card" ]
                    [ a [ Route.href Route.Dashboard, class "btn btn-primary" ] [ text "Back to Dashboard" ] ]
                ]
