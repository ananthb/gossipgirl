module Main exposing (main)

{-| GossipGirl admin SPA entry point.
-}

import Api
import Browser
import Browser.Navigation as Nav
import Html exposing (Html, a, aside, button, div, h1, header, main_, nav, p, span, text)
import Html.Attributes exposing (class, disabled, href, type_)
import Html.Events exposing (onClick)
import Http
import Page.Account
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


type alias Model =
    { key : Nav.Key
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
    , activeOrgId : Maybe String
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
    | ClearOrgFocus


main : Program () Model Msg
main =
    Browser.application
        { init = init
        , view = view
        , update = update
        , subscriptions = \_ -> Sub.none
        , onUrlChange = UrlChanged
        , onUrlRequest = LinkClicked
        }


init : () -> Url -> Nav.Key -> ( Model, Cmd Msg )
init _ url key =
    ( { key = key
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
      , activeOrgId = Nothing
      }
    , Api.getBootstrap GotBootstrap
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
                        loadForRoute bs nextRoute nextModel

                    else
                        ( nextModel, Cmd.none )

                _ ->
                    ( nextModel, Cmd.none )

        GotBootstrap result ->
            case result of
                Ok bs ->
                    let
                        updated =
                            { model
                                | bootstrap = RemoteData.Success bs
                                , authBusy = False
                                , authError = Nothing
                            }
                    in
                    if bs.authenticated then
                        loadForRoute bs updated.route updated

                    else
                        ( updated, Cmd.none )

                Err err ->
                    ( { model
                        | bootstrap = RemoteData.Failure err
                        , authBusy = False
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
            ( { model | bootstrap = RemoteData.Loading }
            , Api.getBootstrap GotBootstrap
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
                , inputsPage = Page.Inputs.init
                , outputsPage = Page.Outputs.init
                , issuesPage = Page.Issues.init
                , digestsPage = Page.Digests.init
                , peoplePage = Page.People.init
              }
            , Api.getBootstrap GotBootstrap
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

                Page.Account.SetOrgFocus maybeOrg ->
                    ( { nextModel | activeOrgId = maybeOrg }, Cmd.map AccountMsg subCmd )

                Page.Account.RefreshBootstrap ->
                    ( nextModel, Cmd.batch [ Cmd.map AccountMsg subCmd, Api.getBootstrap GotBootstrap ] )

        ClearOrgFocus ->
            ( { model | activeOrgId = Nothing }, Cmd.none )


loadForRoute : Bootstrap -> Route -> Model -> ( Model, Cmd Msg )
loadForRoute bs route model =
    let
        isAdmin =
            bs.user |> Maybe.map .isAdmin |> Maybe.withDefault False
    in
    case route of
        Route.Dashboard ->
            let
                ( issuesModel, issuesCmd ) =
                    Page.Issues.load model.issuesPage

                ( digestsModel, digestsCmd ) =
                    Page.Digests.load model.digestsPage
            in
            ( { model | issuesPage = issuesModel, digestsPage = digestsModel }
            , Cmd.batch
                [ Cmd.map IssuesMsg issuesCmd
                , Cmd.map DigestsMsg digestsCmd
                ]
            )

        Route.Inputs ->
            let
                ( subModel, subCmd ) =
                    Page.Inputs.load model.inputsPage
            in
            ( { model | inputsPage = subModel }, Cmd.map InputsMsg subCmd )

        Route.Outputs ->
            let
                ( subModel, subCmd ) =
                    Page.Outputs.load model.outputsPage
            in
            ( { model | outputsPage = subModel }, Cmd.map OutputsMsg subCmd )

        Route.Issues ->
            let
                ( subModel, subCmd ) =
                    Page.Issues.load model.issuesPage
            in
            ( { model | issuesPage = subModel }, Cmd.map IssuesMsg subCmd )

        Route.Digests ->
            let
                ( subModel, subCmd ) =
                    Page.Digests.load model.digestsPage
            in
            ( { model | digestsPage = subModel }, Cmd.map DigestsMsg subCmd )

        Route.Subscribers ->
            let
                ( subModel, subCmd ) =
                    Page.People.loadSubscribers model.peoplePage
            in
            ( { model | peoplePage = subModel }, Cmd.map PeopleMsg subCmd )

        Route.Team ->
            let
                ( subModel, subCmd ) =
                    Page.People.loadTeam isAdmin model.peoplePage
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
                ([ navLink model.route Route.Dashboard
                 , navLink model.route Route.Inputs
                 , navLink model.route Route.Outputs
                 , navLink model.route Route.Subscribers
                 , navLink model.route Route.Issues
                 , navLink model.route Route.Digests
                 ]
                    ++ (if bs.user |> Maybe.map .isAdmin |> Maybe.withDefault False then
                            [ navLink model.route Route.Team ]

                        else
                            []
                       )
                    ++ [ navLink model.route Route.Account ]
                )
            , div [ class "sidebar-footer" ]
                [ case bs.user of
                    Just u ->
                        div [ class "user-chip" ]
                            [ span [ class "user-chip-name" ]
                                [ text
                                    (if String.isEmpty u.name then
                                        u.email

                                     else
                                        u.name
                                    )
                                ]
                            , span [ class "user-chip-email" ] [ text u.email ]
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
                ]
            ]
        , div [ class "workspace" ]
            [ header [ class "mobile-bar" ]
                [ button [ type_ "button", class "btn btn-sm", onClick ToggleDrawer ] [ text "Menu" ]
                , a [ Route.href Route.Dashboard, class "brand-name" ] [ text bs.appName ]
                ]
            , main_ []
                [ case model.activeOrgId of
                    Just focusId ->
                        let
                            orgName =
                                bs.orgs
                                    |> List.filter (\o -> o.id == focusId)
                                    |> List.head
                                    |> Maybe.map .name
                                    |> Maybe.withDefault focusId
                        in
                        div
                            [ class "alert alert-info"
                            , Html.Attributes.style "margin" "12px 24px 0"
                            , Html.Attributes.style "display" "flex"
                            , Html.Attributes.style "justify-content" "space-between"
                            , Html.Attributes.style "align-items" "center"
                            ]
                            [ span [] [ text ("Focused org: " ++ orgName) ]
                            , button [ type_ "button", class "btn btn-sm", onClick ClearOrgFocus ] [ text "Show all orgs" ]
                            ]

                    Nothing ->
                        text ""
                , viewActivePage bs model
                ]
            ]
        ]


navLink : Route -> Route -> Html Msg
navLink current target =
    a
        [ Route.href target
        , class
            (if current == target then
                "nav-link is-active"

             else
                "nav-link"
            )
        ]
        [ span [] [ text (Route.title target) ] ]


viewActivePage : Bootstrap -> Model -> Html Msg
viewActivePage bs model =
    case model.route of
        Route.Dashboard ->
            Page.Dashboard.view bs model.issuesPage.issues model.digestsPage.digests

        Route.Inputs ->
            Html.map InputsMsg (Page.Inputs.view bs model.inputsPage)

        Route.Outputs ->
            Html.map OutputsMsg (Page.Outputs.view bs model.outputsPage)

        Route.Issues ->
            Html.map IssuesMsg (Page.Issues.view bs model.issuesPage)

        Route.Digests ->
            Html.map DigestsMsg (Page.Digests.view bs model.digestsPage)

        Route.Subscribers ->
            Html.map PeopleMsg (Page.People.viewSubscribersPage bs model.peoplePage)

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
